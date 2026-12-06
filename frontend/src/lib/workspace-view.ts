import {
  Blocks,
  Bot,
  Brain,
  Building2,
  CalendarClock,
  ClipboardCheck,
  Compass,
  Factory,
  FlaskConical,
  FolderKanban,
  FolderOpen,
  Gauge,
  Hammer,
  History,
  LayoutDashboard,
  LayoutGrid,
  Lightbulb,
  ListOrdered,
  MessageSquare,
  MessagesSquare,
  Network,
  Plug,
  PlugZap,
  Radar,
  Rocket,
  Route,
  Scale,
  ScrollText,
  Search,
  ServerCog,
  Settings,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  SquareKanban,
  Users,
  Workflow,
} from "lucide-react";

export type TabCategory = "core" | "collaboration" | "operations" | "system";

/**
 * The single workspace-view registry (Wave 7.1).
 *
 * This is the ONLY place a view id is hand-written. `VIEW_IDS`,
 * `WORKSPACE_VIEW_IDS`, the `WorkspaceView` type, NavTabs' `WORKSPACE_TABS`
 * and ChatView's section loaders all derive from these entries, so the old
 * four-place wiring rule (union + routable list + tab row + ChatView import
 * and render case) cannot drift any more: `run-inspector` and `reliability`
 * each shipped reachable-looking but unroutable while the copies disagreed.
 * `workspace-view-registry.test.mjs` pins the derivation.
 *
 * Entry order below is the order the former NavTabs union declared (the
 * `sentinel` / `effects` / `reliability` run stays adjacent and terminal).
 * Display order in the nav is NOT this order: `tabOrder` on each entry is
 * the seat the tab occupied in `WORKSPACE_TABS`, and NavTabs sorts by it.
 * `load` is the section's on-demand loader, or `undefined` for the chat
 * shell itself, which ChatView renders directly.
 */
export const VIEW_REGISTRY = [
  {
    id: "overview",
    label: "Overview",
    icon: Compass,
    blurb: "Every agent, project, run and system surface — organized",
    category: "core",
    isPrimary: true,
    tabOrder: 0,
    load: () => import("@/components/sections/OverviewSection").then((m) => ({ default: m.OverviewSection })),
  },
  {
    id: "chat",
    label: "Chat",
    icon: MessageSquare,
    blurb: "Talk to the agent",
    category: "core",
    isPrimary: true,
    tabOrder: 1,
    load: undefined,
  },
  {
    id: "warroom",
    label: "War Room",
    icon: Building2,
    blurb: "Autonomous AI Software Enterprise War Room",
    category: "core",
    isPrimary: true,
    tabOrder: 2,
    load: () => import("@/components/sections/WarRoomSection").then((m) => ({ default: m.WarRoomSection })),
  },
  {
    id: "deliberation",
    label: "Deliberation",
    icon: Scale,
    blurb: "Staged group deliberation: quorum, dissent and taint",
    category: "core",
    isPrimary: false,
    tabOrder: 3,
    load: () => import("@/components/sections/WarRoomRunsSection").then((m) => ({ default: m.WarRoomRunsSection })),
  },
  {
    id: "bots",
    label: "Bots",
    icon: Bot,
    blurb: "Specialist profiles & team ops",
    category: "core",
    isPrimary: true,
    tabOrder: 4,
    load: () => import("@/components/sections/BotOpsSection").then((m) => ({ default: m.BotOpsSection })),
  },
  {
    id: "company",
    label: "Companies",
    icon: Building2,
    blurb: "Autonomous organizations: charter, workforce, board, budget & loop",
    category: "core",
    isPrimary: true,
    tabOrder: 6,
    load: () => import("@/components/sections/CompanySection").then((m) => ({ default: m.CompanySection })),
  },
  {
    id: "messages",
    label: "Messages",
    icon: MessagesSquare,
    blurb: "Agent chats & group rooms",
    category: "collaboration",
    isPrimary: true,
    tabOrder: 8,
    load: () => import("@/components/sections/MessagesSection").then((m) => ({ default: m.MessagesSection })),
  },
  {
    id: "peers",
    label: "Phoenix Network",
    icon: Network,
    blurb: "Discover, pair & message other Phoenix installations",
    category: "collaboration",
    isPrimary: false,
    tabOrder: 9,
    load: () => import("@/components/sections/PeerNetworkSection").then((m) => ({ default: m.PeerNetworkSection })),
  },
  {
    id: "external-alpha",
    label: "External Phoenix",
    icon: MessagesSquare,
    blurb: "Read every cross-installation conversation, local turn & delivery receipt",
    category: "collaboration",
    isPrimary: false,
    tabOrder: 10,
    load: () => import("@/components/sections/ExternalAlphaSection").then((m) => ({ default: m.ExternalAlphaSection })),
  },
  {
    id: "kanban",
    label: "Board",
    icon: SquareKanban,
    blurb: "Full project kanban board",
    category: "core",
    isPrimary: true,
    tabOrder: 7,
    load: () => import("@/components/sections/KanbanSection").then((m) => ({ default: m.KanbanSection })),
  },
  {
    id: "runs",
    label: "Runs",
    icon: History,
    blurb: "Run history per conversation",
    category: "operations",
    isPrimary: false,
    tabOrder: 15,
    load: () => import("@/components/sections/RunsSection").then((m) => ({ default: m.RunsSection })),
  },
  {
    id: "run-inspector",
    label: "Run inspector",
    icon: Search,
    blurb: "One run in full: prompt, tools, events, files, tokens",
    category: "operations",
    isPrimary: false,
    tabOrder: 16,
    load: () => import("@/components/sections/RunInspectorSection").then((m) => ({ default: m.RunInspectorSection })),
  },
  {
    id: "files",
    label: "Files",
    icon: FolderOpen,
    blurb: "Uploads & generated files",
    category: "operations",
    isPrimary: false,
    tabOrder: 17,
    load: () => import("@/components/sections/FilesSection").then((m) => ({ default: m.FilesSection })),
  },
  {
    id: "scheduled",
    label: "Scheduled",
    icon: CalendarClock,
    blurb: "Recurring background work",
    category: "operations",
    isPrimary: false,
    tabOrder: 18,
    load: () => import("@/components/sections/ScheduledSection").then((m) => ({ default: m.ScheduledSection })),
  },
  {
    id: "subagents",
    label: "Subagents",
    icon: Network,
    blurb: "Helpers the agent spawns",
    category: "operations",
    isPrimary: false,
    tabOrder: 19,
    load: () => import("@/components/sections/SubagentsSection").then((m) => ({ default: m.SubagentsSection })),
  },
  {
    id: "skills",
    label: "Skills",
    icon: Blocks,
    blurb: "Abilities you can toggle",
    category: "operations",
    isPrimary: false,
    tabOrder: 20,
    load: () => import("@/components/sections/SkillsSection").then((m) => ({ default: m.SkillsSection })),
  },
  {
    id: "memory",
    label: "Memory",
    icon: Brain,
    blurb: "What the agent remembers",
    category: "operations",
    isPrimary: false,
    tabOrder: 21,
    load: () => import("@/components/sections/MemorySection").then((m) => ({ default: m.MemorySection })),
  },
  {
    id: "projects",
    label: "Projects",
    icon: FolderKanban,
    blurb: "Every project — solo crews and team crews, end to end",
    category: "core",
    isPrimary: true,
    tabOrder: 5,
    load: () => import("@/components/sections/ProjectsSection").then((m) => ({ default: m.ProjectsSection })),
  },
  {
    id: "dashboard",
    label: "Usage",
    icon: LayoutDashboard,
    blurb: "Activity, tokens & cost",
    category: "operations",
    isPrimary: true,
    tabOrder: 11,
    load: () => import("@/components/sections/DashboardSection").then((m) => ({ default: m.DashboardSection })),
  },
  {
    id: "agents",
    label: "Agents",
    icon: Sparkles,
    blurb: "Custom personas",
    category: "operations",
    isPrimary: false,
    tabOrder: 22,
    load: () => import("@/components/sections/AgentsSection").then((m) => ({ default: m.AgentsSection })),
  },
  {
    id: "vitals",
    label: "Vitals",
    icon: Gauge,
    blurb: "Internet speed, memory, CPU, disks and every subsystem reading in full",
    category: "system",
    isPrimary: false,
    tabOrder: 28,
    load: () => import("@/components/sections/VitalsSection").then((m) => ({ default: m.VitalsSection })),
  },
  {
    id: "team",
    label: "Team Ops",
    icon: Users,
    blurb: "Groups, swarms & jobs",
    category: "collaboration",
    isPrimary: false,
    tabOrder: 12,
    load: () => import("@/components/sections/TeamOpsSection").then((m) => ({ default: m.TeamOpsSection })),
  },
  {
    id: "channels",
    label: "Channels",
    icon: Plug,
    blurb: "Chat apps & integrations",
    category: "collaboration",
    isPrimary: false,
    tabOrder: 14,
    load: () => import("@/components/sections/ChannelsSection").then((m) => ({ default: m.ChannelsSection })),
  },
  {
    id: "workforce",
    label: "Workforce",
    icon: Factory,
    blurb: "Bot inbox, presence, curator & oversight",
    category: "collaboration",
    isPrimary: false,
    tabOrder: 13,
    load: () => import("@/components/sections/WorkforceSection").then((m) => ({ default: m.WorkforceSection })),
  },
  {
    id: "system",
    label: "System",
    icon: ServerCog,
    blurb: "Live status, shortcuts, apps",
    category: "system",
    isPrimary: false,
    tabOrder: 29,
    load: () => import("@/components/sections/SystemSection").then((m) => ({ default: m.SystemSection })),
  },
  {
    id: "integration",
    label: "Integration",
    icon: PlugZap,
    blurb: "Wiring status & opt-in capabilities",
    category: "system",
    isPrimary: false,
    tabOrder: 30,
    load: () => import("@/components/sections/IntegrationSection").then((m) => ({ default: m.IntegrationSection })),
  },
  {
    id: "settings",
    label: "Settings",
    icon: Settings,
    blurb: "Model selection, theme, API diagnostics",
    category: "system",
    isPrimary: true,
    tabOrder: 41,
    load: () => import("@/components/sections/SettingsSection").then((m) => ({ default: m.SettingsSection })),
  },
  {
    id: "workflows",
    label: "Workflows",
    icon: Workflow,
    blurb: "Dynamic flows, goals, checkpoints & jobs",
    category: "operations",
    isPrimary: false,
    tabOrder: 23,
    load: () => import("@/components/sections/WorkflowsSection").then((m) => ({ default: m.WorkflowsSection })),
  },
  {
    id: "forge",
    label: "Forge",
    icon: Hammer,
    blurb: "Skill workshop, evolution, policy & benchmarks",
    category: "operations",
    isPrimary: false,
    tabOrder: 27,
    load: () => import("@/components/sections/ForgeSection").then((m) => ({ default: m.ForgeSection })),
  },
  {
    id: "supervisor",
    label: "Supervisor",
    icon: Radar,
    blurb: "Autonomy loops, Sentinel repairs & signals",
    category: "system",
    isPrimary: false,
    tabOrder: 31,
    load: () => import("@/components/sections/SupervisorSection").then((m) => ({ default: m.SupervisorSection })),
  },
  {
    id: "protocols",
    label: "Protocols",
    icon: Network,
    blurb: "A2A, agent messages, deliveries & MoA",
    category: "system",
    isPrimary: false,
    tabOrder: 32,
    load: () => import("@/components/sections/ProtocolsSection").then((m) => ({ default: m.ProtocolsSection })),
  },
  {
    id: "apex",
    label: "APEX",
    icon: Rocket,
    blurb: "Executive autopilot: contract, missions, invariants",
    category: "system",
    isPrimary: false,
    tabOrder: 33,
    load: () => import("@/components/sections/ApexSection").then((m) => ({ default: m.ApexSection })),
  },
  {
    id: "intelligence",
    label: "Intelligence",
    icon: Gauge,
    blurb: "Control plane: loop health, evidence, metrics & honesty basis",
    category: "system",
    isPrimary: false,
    tabOrder: 35,
    load: () => import("@/components/sections/IntelligenceSection").then((m) => ({ default: m.IntelligenceSection })),
  },
  {
    id: "execution-modes",
    label: "Execution modes",
    icon: Route,
    blurb: "Arena, council, tier and orchestration modes - and which values the Gateway actually reports",
    category: "operations",
    isPrimary: false,
    tabOrder: 26,
    load: () => import("@/components/sections/ExecutionModesSection").then((m) => ({ default: m.ExecutionModesSection })),
  },
  {
    id: "harness-lab",
    label: "Harness Lab",
    icon: FlaskConical,
    blurb: "Recursive harness improvement: candidate bundles, contrasts, the promotion ladder & budgets",
    category: "system",
    isPrimary: false,
    tabOrder: 38,
    load: () => import("@/components/sections/HarnessLabSection").then((m) => ({ default: m.HarnessLabSection })),
  },
  {
    id: "proactive",
    label: "Proactive",
    icon: Lightbulb,
    blurb: "Evidence-backed proposals, the signal inbox & notification policy",
    category: "operations",
    isPrimary: false,
    tabOrder: 24,
    load: () => import("@/components/sections/ProactiveSection").then((m) => ({ default: m.ProactiveSection })),
  },
  {
    id: "utilities",
    label: "Utilities",
    icon: LayoutGrid,
    blurb: "Tool catalogue, cross-session search, learning graph & interrupted-run recovery",
    category: "operations",
    isPrimary: false,
    tabOrder: 25,
    load: () => import("@/components/sections/UtilitiesSection").then((m) => ({ default: m.UtilitiesSection })),
  },
  {
    id: "completion",
    label: "Completion",
    icon: ClipboardCheck,
    blurb: "Acceptance contracts: scope, gates, evidence & the finalization guard",
    category: "system",
    isPrimary: false,
    tabOrder: 39,
    load: () => import("@/components/sections/CompletionSection").then((m) => ({ default: m.CompletionSection })),
  },
  {
    id: "mods",
    label: "Mods",
    icon: ListOrdered,
    blurb: "Mod kernel: ordered policy chain, commands, audit ledger, holds & impact preview",
    category: "system",
    isPrimary: false,
    tabOrder: 40,
    load: () => import("@/components/sections/ModsSection").then((m) => ({ default: m.ModsSection })),
  },
  {
    id: "sentinel",
    label: "Sentinel",
    icon: ShieldAlert,
    blurb: "Repair loop: observed faults, verified fixes, reverts & human handoffs",
    category: "system",
    isPrimary: false,
    tabOrder: 36,
    load: () => import("@/components/sections/SentinelSection").then((m) => ({ default: m.SentinelSection })),
  },
  {
    id: "effects",
    label: "Effects",
    icon: ScrollText,
    blurb: "Effect journal: external effects, digests & reconciliation verdicts",
    category: "system",
    isPrimary: false,
    tabOrder: 37,
    load: () => import("@/components/sections/EffectsSection").then((m) => ({ default: m.EffectsSection })),
  },
  {
    id: "reliability",
    label: "Validation",
    icon: ShieldCheck,
    blurb: "Real tasks the agent ran, and whether the work happened",
    category: "system",
    isPrimary: false,
    tabOrder: 34,
    load: () => import("@/components/sections/ReliabilitySection").then((m) => ({ default: m.ReliabilitySection })),
  },
  {
    id: "runtime-config",
    label: "Runtime config",
    icon: SlidersHorizontal,
    blurb: "Sections, versions, provider keys and reload from disk",
    category: "system",
    isPrimary: false,
    tabOrder: 42,
    load: () => import("@/components/sections/RuntimeConfigSection").then((m) => ({ default: m.RuntimeConfigSection })),
  },
] as const;

export type WorkspaceView = (typeof VIEW_REGISTRY)[number]["id"];

/** Every view id, in registry order. The canonical id list. */
export const VIEW_IDS: readonly WorkspaceView[] = VIEW_REGISTRY.map((entry) => entry.id);

/** Compatibility alias: the routable id list older callers import. */
export const WORKSPACE_VIEW_IDS = VIEW_IDS;

export function isWorkspaceView(value: unknown): value is WorkspaceView {
  return typeof value === "string" && (WORKSPACE_VIEW_IDS as readonly string[]).includes(value);
}

export function workspaceViewFromSearch(search: string): WorkspaceView {
  const requested = new URLSearchParams(search).get("view");
  return isWorkspaceView(requested) ? requested : "chat";
}

export function workspaceViewUrl(
  view: WorkspaceView,
  pathname = "/",
  query: Readonly<Record<string, string>> = {},
): string {
  const params = new URLSearchParams();
  if (view !== "chat") params.set("view", view);
  for (const [key, value] of Object.entries(query)) {
    if (key !== "view") params.set(key, value);
  }
  const search = params.toString();
  return search ? `${pathname}?${search}` : pathname;
}

/**
 * The query parameters each view is allowed to carry in its URL.
 *
 * A section that filters by a project, a company or a room has to survive a
 * reload for its link to be a link at all. It must also *not* leak that filter
 * into an unrelated section: a `?project=` left on the Bots URL means a refresh
 * silently jumps back to that project's inspector, which reads as the nav
 * ignoring the click. So the allowed set is declared per view and every other
 * parameter is dropped on navigation.
 */
export const WORKSPACE_VIEW_PARAMS: Readonly<
  Partial<Record<WorkspaceView, readonly string[]>>
> = {
  projects: ["project"],
  kanban: ["project", "assignee"],
  company: ["company", "panel"],
  messages: ["room"],
};

/** The parameters `view` keeps when it is written to the URL. */
export function workspaceViewParamsFor(view: WorkspaceView): readonly string[] {
  return WORKSPACE_VIEW_PARAMS[view] ?? [];
}

/**
 * Build a view URL that only carries the parameters the view can restore.
 *
 * `workspaceViewUrl` writes whatever it is given; this filters first so a
 * programmatic navigation can pass the current query through without leaking
 * another section's deep-link state into the new one.
 */
export function workspaceViewUrlFor(
  view: WorkspaceView,
  pathname = "/",
  query: Readonly<Record<string, string>> = {},
): string {
  const allowed = workspaceViewParamsFor(view);
  const kept: Record<string, string> = {};
  for (const [key, value] of Object.entries(query)) {
    if (allowed.includes(key)) kept[key] = value;
  }
  return workspaceViewUrl(view, pathname, kept);
}

/**
 * Deep links to a specific target, built in one place.
 *
 * Every surface that links to a project, its board, a room, or a company used
 * to spell out the query itself; a missing key or a renamed parameter then
 * produced a link that silently landed on the section with no target selected.
 * These builders are the single spelling, so `ChatView`'s resolver and the
 * links that feed it cannot disagree about the key names.
 */
export function projectViewUrl(projectId: string): string {
  return workspaceViewUrlFor("projects", "/", { project: projectId });
}

export function boardViewUrl(projectId: string): string {
  return workspaceViewUrlFor("kanban", "/", { project: projectId });
}

/** The board already filtered to ONE bot's cards (a bot page's "open board"). */
export function boardAssigneeUrl(bot: string): string {
  return workspaceViewUrlFor("kanban", "/", { assignee: bot });
}

export function roomViewUrl(room: string): string {
  return workspaceViewUrlFor("messages", "/", { room });
}

export function companyViewUrl(companyId: string, panel?: string): string {
  return workspaceViewUrlFor(
    "company",
    "/",
    panel ? { company: companyId, panel } : { company: companyId },
  );
}

/**
 * The bot detail page route. This is a real route (`/bots/:name`), not a
 * workspace view, so company employee links can send the operator to the full
 * read-only profile page instead of the in-workspace quick panel.
 */
export function botDetailUrl(handle: string): string {
  return `/bots/${encodeURIComponent(handle)}`;
}
