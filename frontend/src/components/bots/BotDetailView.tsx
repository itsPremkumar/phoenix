"use client";

/**
 * Agent Hub (`/bots/:name`) - the professional profile page for one bot.
 *
 * It is still a read-only survey of everything the Gateway reports about one
 * bot, and still deliberately separate from `chat-shell/BotDetailPanel`, which
 * is the *editor* that PATCHes profile fields. What changed is the shape:
 * a header, a summary strip, nine tabs and cards, so an operator can find a
 * section instead of scanning a wall of rows.
 *
 * The information architecture lives in `./hub/agent-hub-sections.ts`:
 * every section has exactly one title and one tab, and no section was dropped
 * in the move. All nine tab panels stay mounted (inactive ones are `hidden`),
 * so every read, generation guard, independent failure state, smoke/delete
 * behavior, profile editor and the 10s event poll behave exactly as before -
 * switching tabs is presentation, not a re-read.
 *
 * Two rules the whole page is built around, both enforced in
 * `lib/bot-detail.ts` rather than here:
 *
 *   1. **Every section fails alone.** Every read settles independently, so a
 *      corrupt group store cannot blank a healthy project list.
 *   2. **Absence is never a value.** A count the Gateway did not send renders
 *      "not reported", never `0`; a list it did not send renders as absent,
 *      never as empty.
 */

import { Building2 } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import Link from "@/components/Link";
import { Btn, Modal } from "@/components/ui";
import type { CapabilityScope } from "@/lib/bot-capabilities";
import {
  type BotDetailBundle,
  type BotGroupRoom,
  type BotMemory,
  type BotProjectRow,
  type BotRouteExtras,
  type BotSkillsWorkspace,
  fetchBotEvents,
  fetchKanbanTasks,
  kanbanTasksFor,
  workRunsForBot,
} from "@/lib/bot-detail";
import { type HubRead, pluginCatalogueIds } from "@/lib/bot-hub-reads";
import { elapsedWords, type FleetHealthSummary } from "@/lib/bot-working-status";
import { archiveBot, botSmokeBadge, deleteBot, runBotSmoke } from "@/lib/bots";
import dynamic from "@/lib/dynamic";
import { fetchPluginInventory } from "@/lib/integration";
import { type KanbanTask, kanbanStatusLabel } from "@/lib/kanban";
import { followVisibility } from "@/lib/visibility";
import {
  boardAssigneeUrl,
  companyViewUrl,
  projectViewUrl,
  roomViewUrl,
  type WorkspaceView,
  workspaceViewUrl,
} from "@/lib/workspace-view";
import { type BotProfile, botDisplayName } from "@/types/bots";
import { loadBotDetail } from "./bot-detail-loader";
import {
  CountRow,
  GroupHeading,
  InfoDisclosure,
  ListState,
  Notice,
  OwnedResource,
  Row,
  Section,
  SmokeBadge,
  TagList,
  VerbatimBadge,
  ViewLink,
} from "./detail-primitives";
import {
  AgentHubCard,
  AgentHubHeader,
  AgentHubSummary,
  AgentHubTabs,
  buildAgentSummary,
  type HubTabId,
  OwnershipCard,
  readableTimestamp,
  SECTION_TITLES,
  SwarmMembershipCard,
  TAB_SOURCES,
  tabId,
  tabPanelId,
} from "./hub";

// Heavy tab panels load on demand: each is its own chunk instead of riding in
// this page's chunk. The tabs themselves still stay mounted (inactive ones are
// `hidden`, not unmounted), so every panel's read keeps running exactly as
// before - only the code that renders it arrives later.
const BotRoutinesPanel = dynamic(
  () => import("./BotRoutinesPanel").then((m) => ({ default: m.BotRoutinesPanel })),
  { loading: () => null },
);
const BotModelConfigPanel = dynamic(
  () => import("./BotModelConfigPanel").then((m) => ({ default: m.BotModelConfigPanel })),
  { loading: () => null },
);
const CapabilityScopePanel = dynamic(
  () => import("./CapabilityScopePanel").then((m) => ({ default: m.CapabilityScopePanel })),
  { loading: () => null },
);
const BotSettingsPanel = dynamic(
  () => import("./settings/BotSettingsPanel").then((m) => ({ default: m.BotSettingsPanel })),
  { loading: () => null },
);
const BotLogsPanel = dynamic(
  () => import("./settings/BotLogsPanel").then((m) => ({ default: m.BotLogsPanel })),
  { loading: () => null },
);
const ProvidersKeysPanel = dynamic(
  () => import("./settings/ProvidersKeysPanel").then((m) => ({ default: m.ProvidersKeysPanel })),
  { loading: () => null },
);
const SafetyApprovalsPanel = dynamic(
  () =>
    import("./settings/SafetyApprovalsPanel").then((m) => ({ default: m.SafetyApprovalsPanel })),
  { loading: () => null },
);
const ToolsSkillsPanel = dynamic(
  () => import("./settings/ToolsSkillsPanel").then((m) => ({ default: m.ToolsSkillsPanel })),
  { loading: () => null },
);
const BotDetailPanel = dynamic(
  () =>
    import("@/components/chat-shell/BotDetailPanel").then((m) => ({ default: m.BotDetailPanel })),
  { loading: () => null },
);
// The remaining tab bodies are independent panels too: each renders only its
// own tab's read, so none has to ride in the page chunk. Same components, same
// props - only the code that renders them arrives with the tab it renders.
const BotLearningTab = dynamic(
  () => import("./BotLearningTab").then((m) => ({ default: m.BotLearningTab })),
  { loading: () => null },
);
const BotMemoryTab = dynamic(
  () => import("./BotMemoryTab").then((m) => ({ default: m.BotMemoryTab })),
  { loading: () => null },
);
const BotSkillsTab = dynamic(
  () => import("./BotSkillsTab").then((m) => ({ default: m.BotSkillsTab })),
  { loading: () => null },
);
const BotAccessTab = dynamic(
  () => import("./BotAccessTab").then((m) => ({ default: m.BotAccessTab })),
  { loading: () => null },
);
const BotEvolutionPanel = dynamic(
  () => import("./BotEvolutionPanel").then((m) => ({ default: m.BotEvolutionPanel })),
  { loading: () => null },
);
const PluginsPanel = dynamic(
  () => import("./settings/PluginsPanel").then((m) => ({ default: m.PluginsPanel })),
  { loading: () => null },
);
const BotScreenPanel = dynamic(
  () => import("./BotScreenPanel").then((m) => ({ default: m.BotScreenPanel })),
  { loading: () => null },
);
const BotSubagentPresetControl = dynamic(
  () =>
    import("@/components/chat-shell/BotSubagentPresetControl").then((m) => ({
      default: m.BotSubagentPresetControl,
    })),
  { loading: () => null },
);

/**
 * Where each block's *full* record lives.
 *
 * Only views that genuinely accept this data are listed. There is
 * deliberately no "open this bot's chat" entry: nothing on the chat surface
 * reads a bot parameter, so such a link would promise a selection it cannot
 * perform — the canonical thread id is printed instead, in its own section.
 */
const REDIRECTS: ReadonlyArray<{ view: WorkspaceView; label: string; why: string }> = [
  { view: "bots", label: "Bots", why: "roster, health strip and filters" },
  { view: "projects", label: "Projects", why: "crews, rosters and the per-project inspector" },
  { view: "company", label: "Company", why: "organizations, roles and units" },
  { view: "kanban", label: "Board", why: "every task, not only this bot's" },
  { view: "messages", label: "Messages", why: "group rooms and direct history" },
  { view: "chat", label: "Chat", why: "the live workspace" },
];

type KanbanState =
  { state: "loading" } | { state: "error"; reason: string } | { state: "ok"; tasks: KanbanTask[] };

/**
 * Why the page cannot address one bot.
 *
 * `not-found` is the existence read's 404: the read answered and the handle
 * names nothing. `unreadable` is an answer that parsed but cannot be used (a
 * malformed profile, a rejected existence read): the bot may well exist, so
 * the header must not borrow the 404's "bot not found" word for it.
 */
type ProfileFailure =
  { kind: "not-found"; reason: string } | { kind: "unreadable"; reason: string };

/**
 * The fleet-summary keys this build renders, typed as `keyof FleetHealthSummary`
 * so a state the Gateway adds is a compile error here rather than a silently
 * dropped row.
 */
const FLEET_SUMMARY_KEYS: ReadonlyArray<keyof FleetHealthSummary> = [
  "total",
  "healthy",
  "stale",
  "stalled",
  "dead",
  "sleeping",
  "suspended",
  "archived",
  "paused",
];

const errText = (err: unknown) => (err instanceof Error ? err.message : String(err));

/**
 * One identity field. `raw` is the server's untouched value (an ISO timestamp)
 * kept as the tooltip while the readable form is shown.
 */
function HubField({
  label,
  value,
  raw,
}: {
  label: string;
  value: string | null | undefined;
  raw?: string | null | undefined;
}) {
  return (
    <div className="min-w-0 border-b border-border/40 pb-1.5">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="break-words text-sm" title={raw ?? undefined}>
        {value ? value : <span className="italic text-muted-foreground">not reported</span>}
      </dd>
    </div>
  );
}

/**
 * A timestamp as the server sent it, plus a readable form when it parses.
 * Numbers stay verbatim because their unit (seconds or millis) is not known
 * here, and guessing one would fabricate a date.
 */
function TimestampText({ value }: { value: string | number | null | undefined }) {
  const raw = value === null || value === undefined || value === "" ? null : String(value);
  const readable = typeof value === "string" ? readableTimestamp(value) : null;
  return (
    <span className="text-muted-foreground" title={raw ?? undefined}>
      {readable ?? raw ?? "no timestamp"}
    </span>
  );
}

/** A locked field: the value the server reports and why it is not editable here. */
function LockedField({
  field,
  value,
  reason,
}: {
  field: string;
  value: string | null;
  reason: string;
}) {
  return <OwnedResource resource={field} value={value} source={reason} />;
}

/** Join reported parts; `null` when none were reported (never an empty string). */
function joinedParts(parts: Array<string | null | undefined>): string | null {
  const kept = parts.filter((part): part is string => Boolean(part));
  return kept.length ? kept.join(" · ") : null;
}

/** Memory ownership: variant and key together, or nothing (never half a claim). */ function memoryOwnership(
  memory: BotMemory | null,
): string | null {
  if (!memory?.declared || !memory.key) return null;
  return `${memory.declared} → ${memory.key}${memory.source ? ` (${memory.source})` : ""}`;
}

/** Skills ownership: the selection mode, or the measured row counts. */
function skillsOwnership(skills: BotSkillsWorkspace | null): string | null {
  if (!skills) return null;
  if (skills.unrestricted === true)
    return "unrestricted - no stored selection, every catalog skill is loadable";
  if (skills.selected === null) return null;
  const authored =
    skills.authored === null ? "authored not reported" : `${skills.authored.length} authored`;
  return `${skills.selected.length} selected · ${authored}`;
}

/** MCP ownership from the capability scope's declared surface. */
function mcpOwnership(scope: CapabilityScope | null): string | null {
  const servers = scope?.declared?.mcp_servers;
  if (servers === null || servers === undefined) return null;
  return servers.length ? servers.join(", ") : "none declared";
}

/** Concurrency/budget caps from the profile route, disclosed as caps. */
function budgetOwnership(limits: BotRouteExtras | null): string | null {
  if (!limits) return null;
  const parts: string[] = [];
  if (limits.max_concurrency !== null) parts.push(`max concurrency ${limits.max_concurrency}`);
  if (limits.budget !== null) {
    const budget = Object.entries(limits.budget)
      .map(([key, value]) => `${key}: ${String(value)}`)
      .join(", ");
    parts.push(`budget ${budget || "(empty object)"}`);
  }
  return parts.length ? parts.join(" · ") : null;
}

/** A quiet inline action that switches the hub tab. */
function TabLink({
  tab,
  onOpen,
  label = "Open settings",
}: {
  tab: HubTabId;
  onOpen: (tab: HubTabId) => void;
  label?: string;
}) {
  return (
    <button
      type="button"
      onClick={() => onOpen(tab)}
      className="text-xs font-medium text-primary hover:underline"
    >
      {label}
    </button>
  );
}

/**
 * One tab panel. Inactive panels stay mounted, only hidden.
 *
 * The source line comes from `TAB_SOURCES`, the one table that names the
 * Gateway routes each tab renders - every panel says where its data is from,
 * so a "not reported" row is attributable to a read rather than to the page
 * forgetting one.
 */
function TabPanel({
  tab,
  active,
  children,
}: {
  tab: HubTabId;
  active: HubTabId;
  children: ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      id={tabPanelId(tab)}
      aria-labelledby={tabId(tab)}
      hidden={active !== tab}
      className="focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas"
    >
      <p className="mb-3 text-xs text-muted-foreground">
        <span className="font-semibold uppercase tracking-wide">Source</span>{" "}
        <span className="break-words font-mono">{TAB_SOURCES[tab]}</span>
      </p>
      {children}
    </div>
  );
}

export function BotDetailView({ name }: { name: string }) {
  // One instance per handle: a route change to another bot starts from fresh
  // state instead of painting the previous bot's reads while the new ones land.
  return <BotDetailContent key={name} name={name} />;
}

function BotDetailContent({ name }: { name: string }) {
  const [bundle, setBundle] = useState<BotDetailBundle | null>(null);
  const [loading, setLoading] = useState(true);
  // The existence read's 404: the handle names no bot. While this is set the
  // section panels are not mounted at all - each of them would probe a bot
  // that is not there, which is exactly the duplicated 404 storm this page
  // used to produce before it resolved the bot first.
  const [missing, setMissing] = useState<ProfileFailure | null>(null);
  // The board is fleet-wide and lives behind its own client, so it is its own
  // read with its own failure — never folded into `fetchBotDetail`, where a
  // board outage would take the profile down with it.
  const [kanban, setKanban] = useState<KanbanState>({ state: "loading" });
  // The page itself stays a read-only survey; editing opens the one editor
  // that already exists (`chat-shell/BotDetailPanel`, which PATCHes through
  // the server's own field list) rather than growing a second field form here.
  const [editing, setEditing] = useState(false);
  // The smoke probe is an ACTION over the read above, so it gets its own state
  // and its own failure line: a probe that could not be started must not blank
  // the profile, and after a run the badge must show the SERVER's recorded
  // outcome (re-read), not the POST body.
  const [smokeBusy, setSmokeBusy] = useState(false);
  const [smokeError, setSmokeError] = useState<string | null>(null);
  // Deleting a bot is destructive and irreversible, so it takes a second
  // click to confirm. After the row is gone the roster is the only place this
  // page can lead to.
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  // Archive is additive beside delete: it keeps the profile for history, so it
  // gets its own confirmation, its own busy flag and its own refusal line
  // instead of sharing delete's (a failed archive must not read as a failed
  // delete, and vice versa).
  const [confirmingArchive, setConfirmingArchive] = useState(false);
  const [archiveBusy, setArchiveBusy] = useState(false);
  const [archiveError, setArchiveError] = useState<string | null>(null);
  const [archiveNotice, setArchiveNotice] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<HubTabId>("overview");
  // The installation's plugin catalogue, read once from the real route. A
  // failed read is kept as a failure and handed to the Plugins panel, which
  // must not render it as "no plugins exist".
  const [pluginCatalogue, setPluginCatalogue] = useState<HubRead<string[]>>({ state: "loading" });
  // The live event poll's own failure. It is shown beside the event list
  // instead of being swallowed: a poll that cannot read is not an idle bot.
  const [eventPollError, setEventPollError] = useState<string | null>(null);
  const navigate = useNavigate();

  // A read issued for one bot must never paint another bot's page. `load`
  // captures a generation token for every call; the route effect adds an
  // `alive` guard so a torn-down effect cannot write either.
  const generation = useRef(0);

  const load = useCallback(
    async (alive: () => boolean = () => true) => {
      const token = ++generation.current;
      // A re-read starts a new generation: the previous poll failure belonged to
      // the superseded read and must not be attributed to this one.
      setEventPollError(null);
      const fresh = () => alive() && generation.current === token;
      void fetchKanbanTasks()
        .then((tasks) => {
          if (!fresh()) return;
          setKanban({ state: "ok", tasks });
        })
        .catch((err: unknown) => {
          if (!fresh()) return;
          setKanban({ state: "error", reason: errText(err) });
        });
      // A malformed profile answer rejects from the loader: land it in the same
      // honest failure state a 404 uses, and mount no section panel over a bot
      // whose profile could not be read.
      const result = await loadBotDetail(name, fresh).catch((err: unknown) => {
        if (!fresh()) return null;
        setMissing({ kind: "unreadable", reason: errText(err) });
        setBundle(null);
        setLoading(false);
        return null;
      });
      if (result === null) return;
      if (result.state === "unknown") {
        // The handle names no bot: keep the honest unknown state and mount no
        // section panel, so nothing probes the missing bot.
        setMissing({ kind: "not-found", reason: result.reason });
        setBundle(null);
      } else {
        setMissing(null);
        setBundle(result.bundle);
      }
      setLoading(false);
    },
    [name],
  );

  // Actions re-read through this: resetting the loading state is an
  // event-caused update, not something the mount effect needs - its initial
  // state is already `loading`.
  const reload = useCallback(async () => {
    setLoading(true);
    setKanban({ state: "loading" });
    await load();
  }, [load]);

  // Void-typed panel props cannot carry the re-read's rejection, so route it
  // into the panel's own error state instead of leaving it unhandled.
  const reloadSafely = useCallback(() => {
    void reload().catch((err: unknown) => {
      setKanban({ state: "error", reason: errText(err) });
    });
  }, [reload]);

  const runSmoke = useCallback(async () => {
    setSmokeError(null);
    setSmokeBusy(true);
    try {
      await runBotSmoke(name);
      await reload();
    } catch (err) {
      setSmokeError(errText(err));
    } finally {
      setSmokeBusy(false);
    }
  }, [name, reload]);

  const runDelete = useCallback(async () => {
    setDeleteError(null);
    setDeleteBusy(true);
    try {
      await deleteBot(name);
      // Everything that caches a roster — Bot Ops, the gallery, the chat
      // roster — refetches when this fires.
      window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
      await navigate(workspaceViewUrl("bots"));
    } catch (err) {
      setDeleteError(errText(err));
      // Rethrow: the ConfirmDialog stays open, shows the reason and keeps its
      // pending state honest instead of closing as if the delete had run.
      throw err;
    } finally {
      setDeleteBusy(false);
    }
  }, [name, navigate]);

  const runArchive = useCallback(async () => {
    setArchiveError(null);
    setArchiveNotice(null);
    setArchiveBusy(true);
    try {
      const result = await archiveBot(name);
      setArchiveNotice(
        result.bot
          ? `Archived ${result.bot.display_name || name}. The profile is kept for history; delete removes it.`
          : `Archived ${name}. The profile is kept for history; delete removes it.`,
      );
      setConfirmingArchive(false);
      window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
      await reload();
    } catch (err) {
      setArchiveError(errText(err));
      // Rethrow so the ConfirmDialog stays open with the server's reason.
      throw err;
    } finally {
      setArchiveBusy(false);
    }
  }, [name, reload]);

  useEffect(() => {
    let alive = true;
    void load(() => alive);
    return () => {
      alive = false;
    };
  }, [load]);

  // The installation-wide plugin catalogue, read once from `GET /plugins`.
  // It is a separate read with its own failure: a dead catalogue must not
  // blank the per-bot plugin settings, and it must never render as an empty
  // catalogue ("no plugins exist").
  useEffect(() => {
    let live = true;
    void fetchPluginInventory().then(
      (inventory) => {
        if (live) setPluginCatalogue({ state: "ok", value: pluginCatalogueIds(inventory.plugins) });
      },
      (err: unknown) => {
        if (live) setPluginCatalogue({ state: "error", reason: errText(err) });
      },
    );
    return () => {
      live = false;
    };
  }, []);

  // The org-event log is the bot's run history, so it is polled on its own:
  // a live log must not depend on re-running the whole 14-read fan-out. A
  // failed poll keeps the last good log AND reports the failure beside it -
  // silence would read as "nothing happened".
  useEffect(() => {
    // Nothing to poll for a handle that names no bot.
    if (missing !== null) return;
    // The notice is scoped to the bot that produced it: a changed handle or a
    // re-run of the effect clears the previous failure before the next tick.
    setEventPollError(null);
    const tick = () => {
      const token = generation.current;
      fetchBotEvents(name)
        .then((events) => {
          // The log belongs to the bot that owned this tick; a route change
          // bumps the generation through `load()` before the new page reads.
          if (generation.current !== token) return;
          setEventPollError(null);
          setBundle((current) =>
            current ? { ...current, events: { state: "ok", value: events } } : current,
          );
        })
        .catch((err: unknown) => {
          // Keep the last good log, but never hide that the poll failed.
          if (generation.current !== token) return;
          setEventPollError(errText(err));
        });
    };
    // The event log is only useful on screen: the poll is cleared in a hidden
    // window and catches up when it is shown again.
    return followVisibility(() => window.setInterval(tick, 10_000), tick);
  }, [name, missing]);

  if (loading && !bundle && missing === null) {
    return <output className="block p-8 text-sm text-muted-foreground">Loading {name}…</output>;
  }

  const profile = bundle?.profile;
  const bot: BotProfile | null = profile?.state === "ok" ? profile.value : null;
  const key = name.trim().toLowerCase();

  // Catalogues offered to the per-bot settings panels. The bot's own lists
  // come from the profile read; the plugin catalogue is the installation-wide
  // `GET /plugins` read above. A failed catalogue read yields no names but its
  // failure is handed to the panel, which says so instead of claiming the
  // catalogue is empty.
  const availableToolsets = bot?.toolsets ?? [];
  const availableSkills = bot?.skills ?? [];
  const availablePlugins = pluginCatalogue.state === "ok" ? pluginCatalogue.value : [];

  const settingsSlots = {
    tools: (
      <ToolsSkillsPanel
        name={name}
        availableToolsets={availableToolsets}
        availableSkills={availableSkills}
      />
    ),
    plugins: (
      <PluginsPanel
        name={name}
        availablePlugins={availablePlugins}
        catalogueLoading={pluginCatalogue.state === "loading"}
        catalogueError={pluginCatalogue.state === "error" ? pluginCatalogue.reason : null}
      />
    ),
    providers: <ProvidersKeysPanel name={name} />,
    safety: <SafetyApprovalsPanel name={name} />,
  };

  // ---- Summary strip inputs (only values that were actually read) ----
  const assignedTasks = kanban.state === "ok" ? kanbanTasksFor(kanban.tasks, name) : null;
  const boardTotal = kanban.state === "ok" ? kanban.tasks.length : null;
  const performance = bundle?.performance;
  const successRatePercent =
    performance?.state === "ok" ? performance.value.success_rate_percent : null;
  const performanceBasis = performance?.state === "ok" ? performance.value.basis : null;

  // Unread comes from the first read that actually reported it. Each read
  // measures the same thing (unread messages), so falling back across them is
  // honest; defaulting to 0 would not be.
  const profileUnread = profile?.state === "ok" ? (profile.value.unread_count ?? null) : null;
  const chatRead = bundle?.chat;
  const chatUnread = chatRead?.state === "ok" ? chatRead.value.unread_count : null;
  const inboxRead = bundle?.inbox;
  const inboxUnread = inboxRead?.state === "ok" ? inboxRead.value.unread_count : null;
  const unreadCount = profileUnread ?? chatUnread ?? inboxUnread;

  const summary = buildAgentSummary({
    tasks: assignedTasks?.length ?? null,
    boardTotal,
    successRatePercent,
    performanceBasis,
    lastActive: bot?.last_active ?? null,
    unread: unreadCount,
  });

  // Badges are measurements: a tab gets one only when a real count exists.
  const tabCounts: Partial<Record<HubTabId, number>> = {};
  const chatMessages = chatRead?.state === "ok" ? chatRead.value.recent : null;
  if (chatMessages && chatMessages.length > 0) tabCounts.chats = chatMessages.length;
  if (assignedTasks && assignedTasks.length > 0) tabCounts.work = assignedTasks.length;
  const memoryRead = bundle?.memory;
  const memoryCount = memoryRead?.state === "ok" ? memoryRead.value.item_count : null;
  if (memoryCount !== null && memoryCount > 0) tabCounts.memory = memoryCount;
  const skillsRead = bundle?.skills;
  const skillRows =
    skillsRead?.state === "ok"
      ? (skillsRead.value.selected?.length ?? 0) +
        (skillsRead.value.authored?.length ?? 0) +
        (skillsRead.value.pending?.length ?? 0)
      : null;
  if (skillRows !== null && skillRows > 0) tabCounts.skills = skillRows;

  const header = (
    <AgentHubHeader
      name={name}
      bot={bot}
      smokeBadge={
        // A 404 is "no such bot": the read answered, and it said the handle
        // names nothing. The verification vocabulary must not borrow the
        // failure sentence for it - and a malformed answer must not borrow the
        // 404's "bot not found" word, because that bot may exist.
        missing !== null ? (
          missing.kind === "not-found" ? (
            <VerbatimBadge value="bot not found" empty="bot not found" />
          ) : (
            <VerbatimBadge value="profile unreadable" empty="profile unreadable" />
          )
        ) : (
          <SmokeBadge badge={botSmokeBadge(bot)} />
        )
      }
      smokeBusy={smokeBusy}
      deleteBusy={deleteBusy}
      confirmingDelete={confirmingDelete}
      archiveBusy={archiveBusy}
      confirmingArchive={confirmingArchive}
      onOpenChat={() => {
        void navigate(workspaceViewUrl("chat"));
      }}
      onEdit={() => setEditing(true)}
      onRunSmoke={() => void runSmoke()}
      onRefresh={() => void reload()}
      onRequestDelete={() => setConfirmingDelete(true)}
      onConfirmDelete={runDelete}
      onCancelDelete={() => setConfirmingDelete(false)}
      onRequestArchive={() => setConfirmingArchive(true)}
      onConfirmArchive={runArchive}
      onCancelArchive={() => setConfirmingArchive(false)}
    />
  );

  // The existence read could not be used: a 404 means the handle names no bot,
  // anything else (a malformed profile, a refused read) means the profile is
  // unreadable and the bot may still exist. Either way, say so once and stop -
  // mounting the tab panels would probe every sub-resource of a bot this page
  // cannot address, which is the duplicated 404 storm this page fixes.
  if (missing !== null) {
    return (
      <main className="mx-auto w-full max-w-[1180px] space-y-6 px-4 py-6 sm:px-6">
        {header}
        {/* No summary strip: every tile would read "not reported" over a bot
            that does not exist or cannot be read, which is noise dressed as a
            measurement. */}
        <div className="rounded-xl border border-destructive/40 bg-destructive/5 p-4" role="alert">
          <p className="text-sm font-medium text-destructive">
            The bot profile could not be loaded.
          </p>
          <p className="mt-1 text-xs text-muted-foreground">
            {missing.kind === "not-found"
              ? "The bot was not found"
              : "The profile answer was unreadable"}
            . Gateway said: <span className="font-mono">{missing.reason}</span>. The identity rows
            below are unknown, not empty.
          </p>
        </div>
      </main>
    );
  }

  return (
    <main className="mx-auto w-full max-w-[1180px] space-y-6 px-4 py-6 sm:px-6">
      {header}

      {smokeError && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          The smoke probe could not be started: <span className="font-mono">{smokeError}</span>.
          Nothing was recorded — the badge above still shows the last smoke the Gateway observed.
        </p>
      )}

      {deleteError && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          The delete was refused: <span className="font-mono">{deleteError}</span>. The profile is
          unchanged, and nothing was removed.
        </p>
      )}

      {archiveError && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          The archive was refused: <span className="font-mono">{archiveError}</span>. The profile is
          unchanged, and nothing was removed.
        </p>
      )}

      {archiveNotice && <Notice tone="good">{archiveNotice}</Notice>}

      <AgentHubSummary items={summary} />

      {/* ---- Where the rest of the record lives: one compact row ---- */}
      <nav
        aria-label="Related views"
        className="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-xs"
      >
        <span className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          Related views
        </span>
        {REDIRECTS.map((r) => (
          <Link
            key={r.view}
            href={workspaceViewUrl(r.view)}
            title={r.why}
            className="rounded-md border border-border/60 px-2 py-0.5 text-muted-foreground hover:bg-muted/40 hover:text-foreground"
          >
            {r.label}
          </Link>
        ))}
      </nav>

      {/* A profile read that failed means every identity field below is unknown.
          Say so once, loudly, rather than rendering a page of "not reported". */}
      {profile?.state === "error" && (
        <div className="rounded-xl border border-destructive/40 bg-destructive/5 p-4" role="alert">
          <p className="text-sm font-medium text-destructive">
            The bot profile could not be loaded.
          </p>
          <p className="mt-1 text-xs text-muted-foreground">
            Gateway said: <span className="font-mono">{profile.reason}</span>. The identity rows
            below are unknown, not empty.
          </p>
        </div>
      )}

      <AgentHubTabs value={activeTab} onChange={setActiveTab} counts={tabCounts} />

      {/* ---- Overview ---- */}
      <TabPanel tab="overview" active={activeTab}>
        <div className="grid gap-6 lg:grid-cols-2">
          <GroupHeading>At a glance</GroupHeading>
          {/* Working now */}
          <Section
            title={SECTION_TITLES.workingNow}
            state={bundle?.working ?? { state: "loading" }}
          >
            {(report) => {
              const runs = workRunsForBot(report, name);
              const pause = bundle?.pause;
              const pausedReason =
                pause?.state === "ok" ? (pause.value.paused?.[key] ?? null) : null;
              const killSwitch = pause?.state === "ok" ? pause.value.active : null;

              return (
                <div className="space-y-3">
                  {/* A pause outranks a live run for the headline, but both facts
                      are shown: an admitted run really is finishing. */}
                  {pausedReason !== null && (
                    <Notice tone="warn">
                      <span className="font-medium">Paused by an operator.</span> {pausedReason}
                    </Notice>
                  )}
                  {killSwitch === true && (
                    <Notice tone="bad">
                      <span className="font-medium">The fleet kill switch is engaged.</span> The
                      Gateway reported it active, so no bot is accepting new work.
                    </Notice>
                  )}
                  {killSwitch === null && pause?.state === "ok" && (
                    <Notice>
                      The kill-switch flag was not reported, so this page cannot say whether the
                      fleet is stopped.
                    </Notice>
                  )}
                  {pause?.state === "error" && (
                    <Notice tone="warn">
                      Pause state could not be read:{" "}
                      <span className="font-mono">{pause.reason}</span>. Working state below is from
                      the run store alone.
                    </Notice>
                  )}

                  {!report.reported && (
                    <p className="text-sm text-muted-foreground">
                      The run store could not be read
                      {report.reason ? (
                        <>
                          : <span className="font-mono">{report.reason}</span>
                        </>
                      ) : null}
                      . This is not a claim that the bot is idle — the store that would answer is
                      unavailable.
                    </p>
                  )}

                  {report.reported && runs.length === 0 && (
                    <p className="text-sm text-muted-foreground">
                      No run is currently attributed to this bot. Attribution is by the run&apos;s
                      assistant id, so a run started from elsewhere is not counted here.
                    </p>
                  )}

                  {runs.length > 0 && (
                    <ul className="space-y-1.5">
                      {runs.map((run) => (
                        <li
                          key={run.run_id}
                          className="rounded-lg border border-border/60 p-2 text-xs"
                        >
                          <div className="flex flex-wrap items-center gap-1.5">
                            <VerbatimBadge value={run.status} empty="status not reported" />
                            <span className="font-mono">{run.run_id}</span>
                          </div>
                          <p className="mt-1 text-foreground/90">
                            {run.thread_title
                              ? `on "${run.thread_title}"`
                              : "on an untitled thread"}
                          </p>
                          <p className="mt-0.5 text-muted-foreground">
                            for {elapsedWords(run.elapsed_seconds)}
                            {run.model_name ? ` · on ${run.model_name}` : " · model not reported"}
                          </p>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              );
            }}
          </Section>

          {/* Liveness */}
          <Section title={SECTION_TITLES.liveness} state={profile ?? { state: "loading" }}>
            {(b) => (
              <div>
                <Row label="Heartbeat" value={b.heartbeat} />
                <Row label="Succession fallback" value={b.succession_fallback} />
                <Row
                  label="Unread messages"
                  value={b.unread_count != null ? String(b.unread_count) : null}
                />
                {/* A withheld body means the gateway found credential-shaped content
                    and chose not to project it. That must be announced, never
                    replaced with a placeholder body. */}
                {b.last_message_withheld ? (
                  <div className="mt-2">
                    <Notice tone="warn">
                      The newest message body was withheld by the gateway because it looked
                      credential-shaped. A message exists; its content was deliberately not
                      projected.
                    </Notice>
                  </div>
                ) : (
                  <Row
                    label="Last message"
                    value={
                      b.last_message_preview ??
                      (b.last_message_sender ? `from ${b.last_message_sender}` : null)
                    }
                  />
                )}
              </div>
            )}
          </Section>

          {/* Performance */}
          <Section
            title={SECTION_TITLES.performance}
            state={bundle?.performance ?? { state: "loading" }}
          >
            {(p) => (
              <div>
                {/* `basis` travels with the numbers: the route reports 0 runs and
                    a 0.0 average for a bot that has never run, and only its own
                    sentence keeps that zero from reading as a measured idle
                    history rather than "nothing was ever recorded". */}
                {p.basis && <p className="mb-2 text-xs italic text-muted-foreground">{p.basis}</p>}
                <Row
                  label="Reputation score"
                  value={p.reputation_score === null ? null : p.reputation_score.toFixed(3)}
                />
                {/* The tier is the server's word, never this build's ranking of it. */}
                <VerbatimBadge value={p.reputation_tier} empty="tier not reported" />
                <Row
                  label="Success rate (%)"
                  value={p.success_rate_percent === null ? null : String(p.success_rate_percent)}
                />
                <CountRow label="Total runs" value={p.total_runs} />
                <CountRow label="Completed runs" value={p.completed_runs} />
                <CountRow label="Failed runs" value={p.failed_runs} />
                <Row
                  label="Avg duration (s)"
                  value={p.avg_duration_seconds === null ? null : String(p.avg_duration_seconds)}
                />
              </div>
            )}
          </Section>

          <GroupHeading>Who this bot is</GroupHeading>
          {/* Identity */}
          <div className="lg:col-span-2">
            <Section
              title={SECTION_TITLES.identity}
              state={profile ?? { state: "loading" }}
              action={<ViewLink view="bots">Open roster</ViewLink>}
            >
              {(b) => (
                <div className="space-y-4">
                  <div>
                    <h3 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                      Profile
                    </h3>
                    <dl className="grid gap-x-6 gap-y-2 sm:grid-cols-2">
                      <HubField label="Internal name" value={b.name} />
                      <HubField label="Display name" value={b.display_name} />
                      <HubField label="Role" value={b.role} />
                      <HubField label="Department" value={b.department} />
                      <HubField label="Reports to" value={b.reports_to} />
                      <HubField
                        label="Version"
                        value={b.version != null ? String(b.version) : null}
                      />
                      <HubField label="Epoch" value={b.epoch} />
                      <HubField label="Avatar" value={b.avatar} />
                    </dl>
                  </div>
                  <div>
                    <h3 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                      Runtime
                    </h3>
                    <dl className="grid gap-x-6 gap-y-2 sm:grid-cols-2">
                      <HubField label="Model" value={b.model} />
                      <HubField
                        label="Created"
                        value={readableTimestamp(b.created_at)}
                        raw={b.created_at}
                      />
                      <HubField
                        label="Updated"
                        value={readableTimestamp(b.updated_at)}
                        raw={b.updated_at}
                      />
                      <HubField
                        label="Last active"
                        value={readableTimestamp(b.last_active)}
                        raw={b.last_active}
                      />
                    </dl>
                  </div>
                </div>
              )}
            </Section>
          </div>

          {/* Soul */}
          <div className="lg:col-span-2">
            <Section title={SECTION_TITLES.soul} state={profile ?? { state: "loading" }}>
              {(b) =>
                b.soul ? (
                  <p className="whitespace-pre-wrap text-sm leading-relaxed text-foreground/90">
                    {b.soul}
                  </p>
                ) : (
                  <p className="text-sm text-muted-foreground">
                    No SOUL recorded for this bot. That is the server&apos;s answer, not a failed
                    read.
                  </p>
                )
              }
            </Section>
          </div>

          {/* Capabilities, MCP grants, sandbox policy and channels live in the
              Access tab; skills and the authored workspace live in Skills. */}

          <GroupHeading>Configuration</GroupHeading>
          {/* Model config summary - the editable panel is in Settings */}
          <AgentHubCard
            title={SECTION_TITLES.modelConfigSummary}
            action={<TabLink tab="settings" onOpen={setActiveTab} />}
          >
            <dl className="space-y-2">
              <div className="flex items-start justify-between gap-4 border-b border-border/40 pb-2">
                <dt className="text-xs text-muted-foreground">Model</dt>
                <dd className="break-words text-right text-sm">
                  {bot?.model ? (
                    bot.model
                  ) : (
                    <span className="italic text-muted-foreground">not reported</span>
                  )}
                </dd>
              </div>
              <div className="flex items-start justify-between gap-4">
                <dt className="text-xs text-muted-foreground">Resolved plan</dt>
                <dd className="text-right text-xs text-muted-foreground">
                  primary, fallbacks and sampling are in Settings
                </dd>
              </div>
            </dl>
          </AgentHubCard>

          {/* Screen summary - the live panel is in Settings */}
          <AgentHubCard
            title={SECTION_TITLES.screenSummary}
            action={<TabLink tab="settings" onOpen={setActiveTab} />}
          >
            <p className="text-sm text-muted-foreground">
              The live screen read and the human-takeover controls open in Settings.
            </p>
          </AgentHubCard>

          {/* Evolution summary - the ledger is in Learning */}
          <AgentHubCard
            title={SECTION_TITLES.evolutionSummary}
            action={<TabLink tab="learning" onOpen={setActiveTab} label="Open learning" />}
          >
            <p className="text-sm text-muted-foreground">
              Soul proposals and the revision timeline open in Learning.
            </p>
          </AgentHubCard>

          <GroupHeading>What this bot owns</GroupHeading>
          <OwnershipCard
            title={SECTION_TITLES.ownership}
            profileId={bundle?.bot_limits?.id ?? null}
            memory={memoryOwnership(memoryRead?.state === "ok" ? memoryRead.value : null)}
            skills={skillsOwnership(skillsRead?.state === "ok" ? skillsRead.value : null)}
            mcpServers={mcpOwnership(
              bundle?.capabilities?.state === "ok" ? bundle.capabilities.value : null,
            )}
            delegation={budgetOwnership(bundle?.bot_limits ?? null)}
          />
        </div>
      </TabPanel>

      {/* ---- Chats ---- */}
      <TabPanel tab="chats" active={activeTab}>
        <div className="space-y-6">
          {/* Chat history */}
          <Section
            title={SECTION_TITLES.chatHistory}
            state={bundle?.chat ?? { state: "loading" }}
            action={
              <button
                type="button"
                onClick={() => {
                  void navigate(workspaceViewUrl("chat"));
                }}
                className="shrink-0 rounded-md border border-border/60 px-2 py-0.5 text-xs text-muted-foreground hover:bg-muted/40 hover:text-foreground"
              >
                Open chat
              </button>
            }
          >
            {(c) => {
              const recent = c.recent;
              return (
                <div className="space-y-3">
                  <div>
                    <Row label="Canonical thread id" value={c.canonical_thread_id} />
                    <Row
                      label="Unread"
                      value={c.unread_count != null ? String(c.unread_count) : null}
                    />
                  </div>

                  <ListState
                    list={recent}
                    noListText="The Gateway sent no message list, so history is unknown rather than empty."
                    emptyText="No messages on the canonical bot-chat thread yet."
                  >
                    {(msgs) => (
                      <ul className="space-y-1.5">
                        {msgs.slice(0, 10).map((m, i) => (
                          <li
                            key={String(m.id ?? i)}
                            className="rounded-lg border border-border/60 p-2 text-xs"
                          >
                            <span className="font-medium">
                              {String(m.sender ?? "unknown sender")}
                            </span>
                            <span className="text-muted-foreground">
                              {" · "}
                              <TimestampText value={m.created_at} />
                            </span>
                            <p className="mt-1 text-foreground/90">
                              {String(m.body ?? "(no body)")}
                            </p>
                          </li>
                        ))}
                        {msgs.length > 10 && (
                          <li className="text-xs text-muted-foreground">
                            Showing the newest 10 of {msgs.length} messages.
                          </li>
                        )}
                      </ul>
                    )}
                  </ListState>
                </div>
              );
            }}
          </Section>
        </div>
      </TabPanel>

      {/* ---- Work ---- */}
      <TabPanel tab="work" active={activeTab}>
        <div className="grid gap-6 lg:grid-cols-2">
          {/* Routines */}
          <div className="lg:col-span-2">
            <Section
              title={SECTION_TITLES.routines}
              state={bundle?.routines ?? { state: "loading" }}
            >
              {(routines) => (
                <BotRoutinesPanel name={name} routines={routines} onChanged={reload} />
              )}
            </Section>
          </div>

          {/* Direct messages - the bot's inbox, read unread_only=false */}
          <Section
            title={SECTION_TITLES.directMessages}
            state={bundle?.inbox ?? { state: "loading" }}
          >
            {(box) => {
              const msgs = box.messages;
              return (
                <div className="space-y-2">
                  <Row
                    label="Unread"
                    value={box.unread_count != null ? String(box.unread_count) : null}
                  />
                  {msgs.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                      Inbox is empty — the server reported no direct messages, read or unread.
                    </p>
                  ) : (
                    <ul className="space-y-1.5">
                      {msgs.slice(0, 20).map((m, i) => (
                        <li
                          key={String(m.id ?? i)}
                          className="rounded-lg border border-border/60 p-2 text-xs"
                        >
                          <span className="font-medium">
                            {String(m.sender ?? "unknown sender")}
                          </span>
                          <span className="text-muted-foreground">
                            {" · "}
                            <TimestampText value={m.created_at} />
                          </span>
                          <p className="mt-1 text-foreground/90">{String(m.body ?? "(no body)")}</p>
                        </li>
                      ))}
                      {msgs.length > 20 && (
                        <li className="text-xs text-muted-foreground">
                          Showing the first 20 of {msgs.length} messages.
                        </li>
                      )}
                    </ul>
                  )}
                </div>
              );
            }}
          </Section>

          {/* Board tasks */}
          <Section
            title={SECTION_TITLES.boardTasks}
            state={
              kanban.state === "ok"
                ? { state: "ok", value: kanban.tasks }
                : kanban.state === "error"
                  ? { state: "error", reason: kanban.reason }
                  : { state: "loading" }
            }
            action={
              <span className="inline-flex items-center gap-1.5">
                {/* The assignee deep link: the board opens already filtered to
                    THIS bot's cards, not the whole shared board. */}
                <Link
                  href={boardAssigneeUrl(name)}
                  className="shrink-0 rounded-md border border-border/60 px-2 py-0.5 text-xs text-muted-foreground hover:bg-muted/40 hover:text-foreground"
                  title={`Open the board filtered to ${name}'s cards`}
                >
                  Open Their Board
                </Link>
                <ViewLink view="kanban">Open Board</ViewLink>
              </span>
            }
          >
            {(tasks) => {
              const mine = kanbanTasksFor(tasks, name);
              return (
                <div className="space-y-3">
                  <p className="text-xs text-muted-foreground">
                    {tasks.length} task{tasks.length === 1 ? "" : "s"} on the board; {mine.length}{" "}
                    assigned to this bot by exact assignee match.
                  </p>
                  <p className="text-xs text-muted-foreground">
                    Delegation caps:{" "}
                    {budgetOwnership(bundle?.bot_limits ?? null) ??
                      "not reported by the profile route"}
                    {" · "}children a delegated run may start are enforced by the delegation policy,
                    not this page.
                  </p>
                  {mine.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                      No board task is assigned to this bot. Unassigned tasks are not counted as
                      this bot&apos;s.
                    </p>
                  ) : (
                    <ul className="space-y-1.5">
                      {mine.map((task) => (
                        <li
                          key={task.id}
                          className="rounded-lg border border-border/60 p-2 text-xs"
                        >
                          <div className="flex flex-wrap items-center gap-1.5">
                            {/* The server's status, verbatim — never coerced into a
                                board column this build happens to know. */}
                            <VerbatimBadge
                              value={kanbanStatusLabel(task.status) ?? task.status}
                              empty="status not reported"
                            />
                            {task.priority && (
                              <span className="rounded-md border border-border/60 px-1.5 py-0.5 text-xs">
                                {task.priority}
                              </span>
                            )}
                          </div>
                          <p className="mt-1 font-medium">{task.title || "(untitled task)"}</p>
                          {task.description && (
                            <p className="mt-0.5 text-muted-foreground">{task.description}</p>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              );
            }}
          </Section>
        </div>
      </TabPanel>

      {/* ---- Organization ---- */}
      <TabPanel tab="organization" active={activeTab}>
        <div className="grid gap-6 lg:grid-cols-2">
          {/* Projects */}
          <Section
            title={SECTION_TITLES.projects}
            state={bundle?.projects ?? { state: "loading" }}
            action={<ViewLink view="projects">Open Projects</ViewLink>}
          >
            {(p) => (
              <div className="space-y-3">
                <ListState
                  list={p.projects}
                  noListText="The Gateway sent no project list, so membership is unknown rather than empty."
                  emptyText="The server reported no projects for this bot."
                >
                  {(rows) => (
                    <ul className="space-y-1.5">
                      {rows.map((row: BotProjectRow) => (
                        <li key={row.id} className="rounded-lg border border-border/60 p-2 text-xs">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="font-medium">{row.name || row.id}</span>
                            <VerbatimBadge
                              value={row.status || null}
                              empty="project status not reported"
                            />
                          </div>
                          <p className="mt-1 text-muted-foreground">
                            {row.role ? `role: ${row.role}` : "role not reported"}
                            {row.member_status ? ` · membership: ${row.member_status}` : ""}
                          </p>
                          {row.id && (
                            <Link
                              href={projectViewUrl(row.id)}
                              className="mt-2 inline-block text-xs font-medium text-primary hover:underline"
                            >
                              Open project hub
                            </Link>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </ListState>

                {p.unreadable && p.unreadable.length > 0 && (
                  <Notice tone="warn">
                    {p.unreadable.length} project{p.unreadable.length === 1 ? " was" : "s were"}{" "}
                    excluded because their crew could not be read. Absence from the list above is
                    not proof of non-membership for those.
                  </Notice>
                )}

                {/* There is no per-bot memory store. Saying so is the honest
                    rendering of an empty memory block — the alternative reads as
                    "this bot has no memory at all", which is false. */}
                {p.memory_scoped && (
                  <p className="rounded-lg border border-border/60 bg-muted/30 p-2 text-xs text-muted-foreground">
                    Memory is scoped <span className="font-mono">{p.memory_scoped}</span>
                    {p.memory_note ? ` — ${p.memory_note}` : ". There is no per-bot memory store."}
                  </p>
                )}
              </div>
            )}
          </Section>

          {/* Company employment */}
          <Section
            title={SECTION_TITLES.companyEmployment}
            state={bundle?.companies ?? { state: "loading" }}
            action={<ViewLink view="company">Open Company</ViewLink>}
          >
            {(c) => (
              <div className="space-y-3">
                {c.note && (
                  <InfoDisclosure summary="How employment is read">{c.note}</InfoDisclosure>
                )}

                <ListState
                  list={c.companies}
                  noListText="The Gateway sent no employment list, so employment is unknown rather than none."
                  emptyText="No organization records an employment for this bot."
                >
                  {(rows) => (
                    <ul className="space-y-1.5">
                      {rows.map((row) => {
                        const employment = row.employment;
                        const status =
                          typeof employment["status"] === "string" ? employment["status"] : null;
                        return (
                          <li
                            key={row.company_id}
                            className="rounded-lg border border-border/60 p-2 text-xs"
                          >
                            <div className="flex flex-wrap items-center gap-1.5">
                              <Link
                                href={companyViewUrl(row.company_id, "workforce")}
                                className="font-medium text-primary hover:underline"
                              >
                                {row.name || row.company_id}
                              </Link>
                              <VerbatimBadge
                                value={row.archetype || null}
                                empty="archetype not reported"
                              />
                              {/* A terminated employment keeps its own status: "no
                                  longer works here" is not "never worked here". */}
                              <VerbatimBadge
                                value={status}
                                empty="employment status not reported"
                              />
                            </div>
                            <p className="mt-1 text-muted-foreground">
                              company state: {row.state || "not reported"}
                              {row.role && typeof row.role["name"] === "string"
                                ? ` · role: ${row.role["name"]}`
                                : " · role not reported"}
                              {row.unit && typeof row.unit["name"] === "string"
                                ? ` · unit: ${row.unit["name"]}`
                                : ""}
                            </p>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </ListState>

                {c.companies_checked !== null && (
                  <p className="text-xs text-muted-foreground">
                    {c.companies_checked} organization{c.companies_checked === 1 ? "" : "s"}{" "}
                    checked.
                  </p>
                )}
              </div>
            )}
          </Section>

          {/* Org position */}
          <Section
            title={SECTION_TITLES.organizationPosition}
            state={bundle?.organization ?? { state: "loading" }}
            action={<ViewLink view="workforce">Open Workforce</ViewLink>}
          >
            {(o) => {
              const reports = o.direct_reports;
              return (
                <div className="space-y-3">
                  {/* The profile's own placement, beside the chart's node below:
                      the two reads can disagree, and both are shown verbatim. */}
                  <Row label="Department (profile)" value={bot?.department ?? null} />
                  <Row label="Reports to (profile)" value={bot?.reports_to ?? null} />
                  {/* The chart's node carries the bot's own department and status.
                      A bot the chart omits (archived rows are excluded) gets that
                      sentence rather than a row of blanks. */}
                  {o.node === null ? (
                    <p className="text-sm text-muted-foreground">
                      The organization chart carries no node for this bot. Retired bots are excluded
                      from it, so this is the chart&apos;s answer, not a failed read.
                    </p>
                  ) : (
                    <>
                      <Row label="Department (chart)" value={o.node.department || null} />
                      <Row label="Status (chart)" value={o.node.status || null} />
                      <div className="flex items-center gap-1.5">
                        <span className="text-xs text-muted-foreground">Position</span>
                        <VerbatimBadge
                          value={o.is_root === null ? null : o.is_root ? "root" : "subordinate"}
                          empty="not reported"
                        />
                      </div>
                    </>
                  )}

                  <div>
                    <p className="mb-1.5 text-xs text-muted-foreground">
                      Reports directly to this bot
                    </p>
                    {/* `reports_to` is on the profile; *its subordinates* appear
                        nowhere else, which is what this block is for. */}
                    {reports === null ? (
                      <p className="text-sm text-muted-foreground">
                        The chart did not say whether anyone reports to this bot.
                      </p>
                    ) : (
                      <TagList items={reports} empty="No bot reports directly to this one." />
                    )}
                  </div>

                  <CountRow label="Bots in chart" value={o.total_bots} />
                </div>
              );
            }}
          </Section>

          {/* Groups & subgroups */}
          <div className="lg:col-span-2">
            <Section
              title={SECTION_TITLES.groupsSubgroups}
              state={bundle?.groups ?? { state: "loading" }}
              action={<ViewLink view="messages">Open Messages</ViewLink>}
            >
              {(g) => (
                <div className="space-y-3">
                  {g.rooms_checked !== null && (
                    <p className="text-xs text-muted-foreground">
                      {g.rooms_checked} room{g.rooms_checked === 1 ? "" : "s"} checked.
                    </p>
                  )}
                  {g.note && (
                    <InfoDisclosure summary="How group membership is read">{g.note}</InfoDisclosure>
                  )}

                  <ListState
                    list={g.rooms}
                    noListText="The Gateway sent no room list, so group membership is unknown rather than empty."
                    emptyText="This bot appears in no group room — not directly, by rule, or by inheritance."
                  >
                    {(rooms) => (
                      <ul className="space-y-1.5">
                        {rooms.map((room: BotGroupRoom) => (
                          <li
                            key={room.room_id || room.name}
                            className="rounded-lg border border-border/60 p-2 text-xs"
                          >
                            <div className="flex flex-wrap items-center gap-1.5">
                              {/* The room name is the deep link: the Messages view owns
                                  the conversation, so a click lands on THIS room. */}
                              <Link
                                href={roomViewUrl(room.name)}
                                className="font-medium text-primary hover:underline"
                                title={`Open the ${room.name} room`}
                              >
                                {room.name}
                              </Link>
                              <VerbatimBadge value={room.mode || null} empty="mode not reported" />
                              <VerbatimBadge
                                value={room.lifecycle || null}
                                empty="lifecycle not reported"
                              />
                            </div>
                            {room.path.length > 1 && (
                              <p
                                className="mt-1 truncate font-mono text-xs text-muted-foreground"
                                title={room.path.join(" / ")}
                              >
                                {room.path.join(" / ")}
                              </p>
                            )}
                            <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                              {room.origins.map((o) => (
                                <span
                                  key={o}
                                  className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 font-mono text-xs"
                                >
                                  {o}
                                </span>
                              ))}
                              <span
                                className={`rounded-full border px-2 py-0.5 text-xs ${
                                  room.effective
                                    ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
                                    : "border-border/60 bg-muted/30 text-muted-foreground"
                                }`}
                              >
                                {room.effective ? "can take part" : "cannot take part"}
                              </span>
                            </div>
                            <p className="mt-1 text-muted-foreground">
                              {/* Both counts always travel together: "3 direct" over
                                  six visible members would be a fabricated count. */}
                              {room.direct_count ?? "—"} direct · {room.effective_count ?? "—"}{" "}
                              effective
                              {room.parent_count !== null
                                ? ` · ${room.parent_count} parent${room.parent_count === 1 ? "" : "s"}`
                                : ""}
                            </p>
                          </li>
                        ))}
                      </ul>
                    )}
                  </ListState>

                  {g.unreadable && g.unreadable.length > 0 && (
                    <Notice tone="warn">
                      {g.unreadable.length} room{g.unreadable.length === 1 ? "" : "s"} could not be
                      rostered. The bot may be a member of those; this read does not know.
                    </Notice>
                  )}
                </div>
              )}
            </Section>
          </div>

          {/* Fleet context */}
          <Section
            title={SECTION_TITLES.fleetContext}
            state={bundle?.fleetHealth ?? { state: "loading" }}
            action={<ViewLink view="bots">Open Roster</ViewLink>}
          >
            {(health) => (
              <div>
                {/* `normalizeHealthOverview` reads the summary key by key, so a
                    state this Gateway does not know renders "not reported"
                    here rather than as `0`, which would claim the monitor
                    measured an empty fleet. */}
                <div className="grid grid-cols-2 gap-x-6">
                  {FLEET_SUMMARY_KEYS.map((k) => (
                    <CountRow key={k} label={k} value={health.summary[k]} />
                  ))}
                </div>
                <Row
                  label="Fleet health score"
                  value={
                    health.fleet_health_score === null ? null : String(health.fleet_health_score)
                  }
                />
                <p className="mt-2 text-xs text-muted-foreground">
                  The fleet-wide heartbeat summary. It is context for this bot, not a per-bot
                  verdict — this bot&apos;s own row is in the Liveness section.
                </p>
              </div>
            )}
          </Section>

          {/* Swarms */}
          <div className="lg:col-span-2">
            <SwarmMembershipCard title={SECTION_TITLES.swarms} />
          </div>

          {/* Organization events */}
          <div className="lg:col-span-2">
            {eventPollError !== null && (
              <div className="mb-3">
                <Notice tone="warn">
                  The live event poll failed: <span className="font-mono">{eventPollError}</span>.{" "}
                  {bundle?.events?.state === "ok"
                    ? "The list below is the last successful read, not current."
                    : "No event list has been read, so the audit trail is unknown."}
                </Notice>
              </div>
            )}
            <Section
              title={SECTION_TITLES.organizationEvents}
              state={bundle?.events ?? { state: "loading" }}
            >
              {(e) => (
                <div className="space-y-3">
                  <p className="text-xs text-muted-foreground">
                    {e.count !== null
                      ? `${e.count} event${e.count === 1 ? "" : "s"} recorded with this bot as actor.`
                      : "The Gateway sent no event count."}
                    {e.complete === false
                      ? " The list below is shorter than the reported count."
                      : ""}
                  </p>
                  <ListState
                    list={e.events}
                    noListText="The Gateway sent no event list, so the audit trail is unknown rather than empty."
                    emptyText="No organization event names this bot as its actor."
                  >
                    {(rows) => (
                      <ul className="space-y-1.5">
                        {rows.slice(0, 20).map((ev) => (
                          <li
                            key={`${String(ev.created_at ?? "")}-${ev.event_type ?? ""}-${String(ev.target ?? "")}`}
                            className="rounded-lg border border-border/60 p-2 text-xs"
                          >
                            <div className="flex flex-wrap items-center gap-1.5">
                              <VerbatimBadge
                                value={typeof ev.event_type === "string" ? ev.event_type : null}
                                empty="event type not reported"
                              />
                              <span className="text-xs">
                                <TimestampText value={ev.created_at} />
                              </span>
                            </div>
                            <p className="mt-1 text-muted-foreground">
                              {ev.target ? `target: ${String(ev.target)}` : "target not reported"}
                            </p>
                          </li>
                        ))}
                        {rows.length > 20 && (
                          <li className="text-xs text-muted-foreground">
                            Showing the first 20 of {rows.length} events.
                          </li>
                        )}
                      </ul>
                    )}
                  </ListState>
                </div>
              )}
            </Section>
          </div>
        </div>
      </TabPanel>

      {/* ---- Access ---- */}
      <TabPanel tab="access" active={activeTab}>
        <div className="grid gap-6 lg:grid-cols-2">
          {/* Capabilities */}
          <div className="lg:col-span-2">
            <Section title={SECTION_TITLES.capabilities} state={profile ?? { state: "loading" }}>
              {(b) => (
                <div className="space-y-3">
                  <div>
                    <p className="mb-1.5 text-xs text-muted-foreground">Declared capabilities</p>
                    <TagList items={b.capabilities} empty="None declared." />
                  </div>
                  <div>
                    <p className="mb-1.5 text-xs text-muted-foreground">Responsibilities</p>
                    <TagList items={b.responsibilities} empty="None recorded." />
                  </div>
                  {/* The scoping read is its own route with its own failure, so it
                      renders from the bundle's `capabilities` slot — never from the
                      profile above (a failed profile read must not silently scope
                      this panel out of existence, and vice versa). */}
                  <CapabilityScopePanel
                    name={name}
                    state={bundle?.capabilities ?? { state: "loading" }}
                    onSaved={reload}
                  />
                </div>
              )}
            </Section>
          </div>

          <div className="lg:col-span-2">
            <BotAccessTab
              name={name}
              botId={bundle?.bot_limits?.id ?? null}
              capabilities={bundle?.capabilities ?? { state: "loading" }}
            />
          </div>
        </div>
      </TabPanel>

      {/* ---- Memory ---- */}
      <TabPanel tab="memory" active={activeTab}>
        <BotMemoryTab
          name={name}
          state={bundle?.memory ?? { state: "loading" }}
          onChanged={reload}
        />
      </TabPanel>

      {/* ---- Skills ---- */}
      <TabPanel tab="skills" active={activeTab}>
        <BotSkillsTab
          profile={profile ?? { state: "loading" }}
          state={bundle?.skills ?? { state: "loading" }}
          onRetry={reloadSafely}
        />
      </TabPanel>

      {/* ---- Learning ---- */}
      <TabPanel tab="learning" active={activeTab}>
        <div className="space-y-6">
          <AgentHubCard title={SECTION_TITLES.evolution}>
            <BotEvolutionPanel name={name} onChanged={reloadSafely} />
          </AgentHubCard>
          <BotLearningTab botId={bundle?.bot_limits?.id ?? null} />
        </div>
      </TabPanel>

      {/* ---- Settings ---- */}
      <TabPanel tab="settings" active={activeTab}>
        <div className="space-y-6">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <p className="text-xs text-muted-foreground">
              Every per-bot settings surface lives here. Each panel reads and saves its own section,
              so one failed read never blanks the others.
            </p>
            <Btn
              variant="ghost"
              onClick={() => setEditing(true)}
              disabled={!bot}
              title={
                bot
                  ? "Open the profile editor"
                  : "The profile could not be read, so there is nothing to edit"
              }
            >
              Edit profile…
            </Btn>
          </div>

          <BotSettingsPanel
            name={name}
            registered={settingsSlots}
            profile={bot}
            profileKnown={profile?.state === "ok"}
          />

          {/* Fields this page cannot edit, each with the reason and the place
              that owns it - so a missing input never looks like a bug. */}
          <AgentHubCard title={SECTION_TITLES.lockedFields}>
            <dl className="grid gap-x-6 gap-y-2 sm:grid-cols-2">
              <LockedField
                field="Internal name"
                value={bot?.name ?? null}
                reason="The route key and roster identity. Renaming is not a profile edit: links and the memory scope key are built from it."
              />
              <LockedField
                field="Bot record id"
                value={bundle?.bot_limits?.id ?? null}
                reason="Assigned by the store; the memory scope and the channel bindings are keyed by it."
              />
              <LockedField
                field="Lifecycle status"
                value={bot?.status ?? null}
                reason="Changed through Archive / pause / resume, which record who and why - not by typing a status."
              />
              <LockedField
                field="Version / epoch"
                value={joinedParts([
                  bot?.version !== undefined ? `v${bot.version}` : null,
                  bot?.epoch ? `epoch ${bot.epoch}` : null,
                ])}
                reason="The server-computed fingerprint of the run-shaping profile; it moves only when the server recomputes it."
              />
              <LockedField
                field="Created / updated / last active"
                value={joinedParts([
                  bot?.created_at
                    ? `created ${readableTimestamp(bot.created_at) ?? bot.created_at}`
                    : null,
                  bot?.updated_at
                    ? `updated ${readableTimestamp(bot.updated_at) ?? bot.updated_at}`
                    : null,
                  bot?.last_active
                    ? `active ${readableTimestamp(bot.last_active) ?? bot.last_active}`
                    : null,
                ])}
                reason="Server clock values; nothing on this page may set them."
              />
              <LockedField
                field="Smoke verdict"
                value={bot?.smoke?.status ?? null}
                reason="Only a smoke probe writes it; the header badge shows the last recorded outcome (More → Run smoke)."
              />
              <LockedField
                field="Memory scope"
                value={memoryOwnership(memoryRead?.state === "ok" ? memoryRead.value : null)}
                reason="Declared in the bot's metadata and read in Memory; changing it would strand the rows already stored."
              />
            </dl>
          </AgentHubCard>

          {/* Model configuration (its own read, its own failure state) */}
          <BotModelConfigPanel name={name} botModel={bot?.model ?? null} />

          {/* Subagent preset assignment (server-owned catalog, per-bot selection) */}
          <AgentHubCard title={SECTION_TITLES.subagentPreset}>
            <BotSubagentPresetControl botId={bot?.name ?? name} />
          </AgentHubCard>

          {/* Per-bot visual screen & human takeover */}
          <BotScreenPanel name={name} />

          {/* Logs is not a shell slot: it is its own panel, under its own read. */}
          <BotLogsPanel name={name} />
        </div>
      </TabPanel>

      <p className="flex items-center gap-1.5 pt-2 text-xs text-muted-foreground">
        <Building2 className="size-3" />
        Every value above is read from the Gateway. Anything it did not report is shown as
        &ldquo;not reported&rdquo; rather than as a default, and each section fails on its own.
      </p>

      {/* The editor exists exactly once (`chat-shell/BotDetailPanel`, which
          PATCHes through the server's own accepted field list). Editing here
          opens that panel in a modal and re-reads the survey on save, so this
          page shows the server's answer — never the draft that was typed. */}
      {editing && bot && (
        <Modal
          title={`Edit ${botDisplayName(bot)}`}
          subtitle="Saves PATCH this bot's profile on the Gateway; the page re-reads its answer on save."
          onClose={() => setEditing(false)}
          className="max-w-lg bg-card border-l border-border"
        >
          <BotDetailPanel
            bot={bot}
            onSaved={() => {
              void reload();
            }}
          />
        </Modal>
      )}
    </main>
  );
}
