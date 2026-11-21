export const WORKSPACE_VIEW_IDS = [
  "overview",
  "chat",
  "warroom",
  "deliberation",
  "bots",
  "company",
  "messages",
  "peers",
  "external-alpha",
  "kanban",
  "runs",
  // `run-inspector` was missing here while `NavTabs.tsx` declared it, so
  // `isWorkspaceView("run-inspector")` returned false for a view the UI
  // navigates to. Documented in docs/WIRING_AUDIT.md §1.11 as a live bug.
  "run-inspector",
  "files",
  "scheduled",
  "subagents",
  "skills",
  "memory",
  "projects",
  "dashboard",
  "agents",
  "team",
  // The full system-and-network monitor behind the header vitals strip. Clicking
  // a cluster in the strip opens it, so it must resolve from `?view=` like every
  // other id.
  "vitals",
  "channels",
  "workforce",
  "system",
  "integration",
  "settings",
  "workflows",
  "forge",
  "supervisor",
  "protocols",
  // The APEX executive control plane. Listed here for the same reason the two
  // ids below are: `WORKSPACE_VIEW_IDS` is a second list of the `WorkspaceView`
  // union, so an id that reaches the nav but not this file makes `?view=apex`
  // silently fall back to `chat`.
  "apex",
  // `reliability` was missing here while `NavTabs.tsx` declared it, so
  // `isWorkspaceView("reliability")` returned false and `?view=reliability`
  // silently fell back to `chat` — the same defect `run-inspector` had above.
  // `workspace-nav.test.mjs` now pins this list against the tab list in both
  // directions so neither can drift again.
  "reliability",
  // The intelligence control plane: `?view=intelligence` must resolve like
  // every other id, so this list stays a sibling of the `WorkspaceView` union.
  "intelligence",
  // The proactive agenda: proposals, the signal inbox and the notification
  // policy. Declared for the same reason as the ids around it: without this
  // entry the view falls back to the chat surface while the nav offers a tab
  // that appears to go nowhere.
  "proactive",
  // The utility surfaces: tool catalogue, cross-session search, learning graph
  // and interrupted-run recovery. Declared here so the view resolves from a URL
  // like every other id.
  "utilities",
  // The Sentinel repair loop's own surface: signals, repairs, reverts,
  // per-kind verdicts and the human handoffs it could not close. Declared
  // before `reliability` for the same reason as the two above — `reliability`
  // stays the terminal member.
  "sentinel",
  // The effect journal (reconciliation console). Same reason as the id above:
  // without this entry `?view=effects` silently falls back to `chat` while the
  // nav still offers a tab that appears to go nowhere.
  "effects",
  // The acceptance-contract ledger (scopes, gates, evidence, the finalization
  // guard). Declared for the same reason as the ids above: without this entry
  // `?view=completion` silently falls back to `chat` while the nav offers a
  // tab that appears to go nowhere.
  "completion",
  // The Alpha Mod Kernel operator surface (chain, commands, audit ledger,
  // holds, impact preview). Declared for the same reason as the ids above:
  // without this entry `?view=mods` silently falls back to `chat` while the
  // nav offers a tab that appears to go nowhere.
  "mods",
  // The catalogue that names every execution and delegation mode and states,
  // per row, whether its value is measured by the Gateway or merely configured.
  // Declared for the same reason as the ids above: without this entry
  // `?view=execution-modes` silently falls back to `chat` while the nav offers a
  // tab that appears to go nowhere.
  "execution-modes",
  // The recursive harness improvement lab (bundle tree, promotion ladder,
  // experience library, budget ledger). Declared for the same reason as the ids
  // above: without this entry the view falls back to `chat` while the nav
  // offers a tab that appears to go nowhere.
  "harness-lab",
] as const;

export type WorkspaceView = (typeof WORKSPACE_VIEW_IDS)[number];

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
