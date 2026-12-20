"use client";

import React, {
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ChevronRight,
  ChevronDown,
  ChevronUp,
  Folder,
  FolderOpen,
  MessageSquare,
  MoreHorizontal,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
  Star,
  Code2,
  Users,
  Sparkles,
} from "lucide-react";
import { type BotProfile, botDisplayName} from "@/types/bots";
import Link from "@/components/Link";
import type { InspectorTab } from "@/lib/project-hub";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import { type Project, listBotProjects, scopeProjectsToBot } from "@/lib/projects";
import {
  botPresence,
  countLoadedProjectConversations,
  dedupeBots,
  groupConversations,
  pluralCount,
  presenceLabel,
  railRowFor,
  readProjectRailRows,
  type ProjectRailRow,
} from "@/lib/chat-shell";
import { groupThreadsByAge, nextGrowCount } from "@/lib/chat-experience";
import { errMsg, send } from "@/lib/http";
import { removeLocalThread, upsertLocalThread } from "@/lib/history-store";
import { useFloatingMenu } from "@/lib/use-floating-menu";
import { settleRead, type AsyncRead } from "@/lib/use-async-read";
import { PresenceDot } from "./Honest";
import { BotDropdownMenu } from "./BotDropdownMenu";
import { ProjectDropdownMenu } from "./ProjectDropdownMenu";
import dynamic from "@/lib/dynamic";
import { deleteThread, threadTitle } from "@/lib/threads-ext";
import type { Thread } from "@/types/chat";
import type { WorkspaceView } from "@/lib/workspace-view";

// The create-project dialog stays closed until the operator asks for it; its
// form (and the folder picker behind it) must not ride in the entry graph.
const NewProjectDialog = dynamic(
  () => import("./NewProjectDialog").then((m) => ({ default: m.NewProjectDialog })),
  { loading: () => null },
);
// Deletion confirms through this dialog, opened only from the row menu.
const ConfirmDialog = dynamic(
  () =>
    import("@/components/primitives/overlays/ConfirmDialog").then((m) => ({
      default: m.ConfirmDialog,
    })),
  { loading: () => null },
);

/**
 * How many rows a rail list shows before its `Show more` control.
 *
 * One fixed number, written once, so the compact reading of the sidebar is a
 * deliberate setting rather than two literals that can drift apart — and so an
 * operator changing it edits one place. Expanding a list is a *manual*
 * decision: the rows that stay hidden are hidden by this number, never by the
 * viewport. What changed is that an expanded list is now reachable — the
 * sidebar hands its whole column to one scroll region (see `ThreadSidebar`),
 * so 237 rows scroll instead of overflowing a container that could not scroll.
 */
const SIDEBAR_ROW_LIMIT = 6;

export interface BotWorkspaceRailProps {
  bots: BotProfile[];
  activeBot: BotProfile | null;
  /** Every conversation the parent already scoped to the selected bot. */
  threads: Thread[];
  projects: Project[];
  activeThreadId: string | null;
  /** The project the *open* conversation belongs to, or `null`. */
  activeProjectId: string | null;
  onSelectBot: (bot: BotProfile | null) => void;
  onSelectThread: (threadId: string) => void;
  /** Open a blank conversation, optionally already scoped to a project. */
  onNewConversation: (projectId: string | null) => void;
  onPickProject: (projectId: string | null) => void;
  onOpenView: (view: WorkspaceView) => void;
  onProjectsChanged: () => void;
  /**
   * Open a project's full read (the Projects view's drill-down), optionally on
   * one of its tabs.
   *
   * Offered in the rail's per-project menu, because this list is where a
   * project is reached from the sidebar — and "Project overview" beside it
   * only points the *view* at Projects, leaving the operator to find the
   * project again in a list that may hold hundreds. Optional: without it the
   * menu simply omits the row.
   *
   * `onPickProject` is deliberately NOT this rail's navigation handler: it
   * moves the active conversation into the project (see `ChatView`), which a
   * control that only wants to *look at* a project must never do.
   */
  onOpenProjectDetails?: ((projectId: string, tab?: InspectorTab) => void) | undefined;
  /**
   * Open this project's board in the Kanban view, already filtered to it.
   *
   * Optional, so the rail stays renderable without it: the Tasks controls are
   * withheld rather than falling back to an unfiltered board that would show
   * every project at once.
   */
  onOpenProjectBoard?: ((projectId: string) => void) | undefined;
  /** Pinned conversation ids, shared with the roster's filter chips. */
  pinnedThreadIds?: string[] | undefined;
  /** Pin or unpin one conversation from its row. */
  onTogglePin?: ((threadId: string) => void) | undefined;
}

/**
 * What a conversation row needs from whoever owns the thread list.
 *
 * `BotWorkspaceRail` is mounted inside `ChatShell`, whose props do not carry
 * these callbacks, so `ThreadSidebar` provides them around the shell. The
 * defaults keep the rail renderable on its own: a row still performs its
 * action and hides or renames itself, it just cannot ask the parent to
 * re-read the list.
 */
export interface ThreadRowActionsContextValue {
  /** Re-read the conversation list after a rename or delete. */
  onThreadsChanged?: (() => void) | undefined;
  /** Why the conversation list could not be read, or null. */
  threadsError?: string | null | undefined;
  /** True while the conversation list is still being read. */
  threadsLoading?: boolean | undefined;
  /** Ask the owner to try the conversation list again. */
  onRetryThreads?: (() => void) | undefined;
}

export const ThreadRowActionsContext =
  React.createContext<ThreadRowActionsContextValue>({});

/**
 * Rename one conversation through the route the Gateway actually serves.
 *
 * `PATCH /api/threads/{id}` reads the title from the request's top-level
 * `title` field (`patch_thread` in
 * `crates/hosts/phoenix-api-core/src/core/threads.rs`), not from `metadata`:
 * a `{ metadata: { title } }` body is ignored while the handler answers
 * `{ updated: true }` - a rename that reports success and changes nothing.
 * `renameThread` in `lib/threads-ext.ts` sends the same top-level body; this
 * helper is what the rail rows and the sidebar list call.
 */
export async function renameConversationTitle(
  threadId: string,
  title: string,
): Promise<void> {
  await send(`/threads/${encodeURIComponent(threadId)}`, "PATCH", { title });
}

export function BotWorkspaceRail(props: BotWorkspaceRailProps) {
  const {
    bots,
    activeBot,
    threads,
    projects,
    activeThreadId,
    activeProjectId,
    onSelectBot,
    onSelectThread,
    onNewConversation,
    onPickProject,
    onOpenView,
    onProjectsChanged,
    onOpenProjectDetails,
    onOpenProjectBoard,
    pinnedThreadIds = [],
    onTogglePin,
  } = props;

  const [standaloneCollapsed, setStandaloneCollapsed] = useState(false);
  const [projectsCollapsed, setProjectsCollapsed] = useState(false);
  const [projectScope, setProjectScope] = useState<"bot" | "all">("bot");
  // The list's failure state comes from the owner (`ThreadSidebar`): this rail
  // renders conversations it was handed and cannot tell a failed read from a
  // genuinely empty one by itself.
  const { threadsError, threadsLoading, onRetryThreads } = useContext(
    ThreadRowActionsContext,
  );
  /**
   * The selected bot's project memberships, from ONE aggregated read.
   *
   * Keyed by the bot it answers for: a read that lands after the operator has
   * already picked another bot is discarded by the `bot ===` check below rather
   * than applied to the new selection.
   */
  const [membership, setMembership] = useState<{
    bot: string;
    projectIds: ReadonlySet<string>;
  } | null>(null);
  const [membershipError, setMembershipError] = useState<{
    bot: string;
    message: string;
  } | null>(null);
  // Monotonic token for membership retries: the Retry controls bump it, which
  // makes the request value below new and re-runs the read. A different bot or
  // a new project list re-runs it through their own part of that value.
  const [membershipRefresh, setMembershipRefresh] = useState(0);

  const [rows, setRows] = useState<ProjectRailRow[] | null>(null);
  const [rowsError, setRowsError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [creating, setCreating] = useState(false);
  const [showAllProjects, setShowAllProjects] = useState(false);
  const [showAllStandalone, setShowAllStandalone] = useState(false);
  /**
   * Extra standalone rows revealed by scrolling.
   *
   * The fixed cap is still the first page (and the manual Show more control is
   * unchanged), but reaching the end of the list grows it one page at a time
   * instead of making the operator click for every screen. Kept separate from
   * `showAllStandalone` so "Show fewer" can collapse back to the first page.
   */
  const [standaloneGrowth, setStandaloneGrowth] = useState(0);
  const loadMoreRef = useRef<HTMLDivElement | null>(null);
  const [expandedProjects, setExpandedProjects] = useState<
    Record<string, boolean>
  >({});
  const generationRef = useRef(0);

  const botName = activeBot ? activeBot.name : null;

  /**
   * Everything a membership read is keyed by, as one request value.
   *
   * `GET /bots/{name}/projects` takes only the bot's handle, but the answer
   * goes stale as soon as the project list changes (a create, delete or
   * rename), and the Retry controls below must be able to ask again on demand.
   * Folding the three triggers into one value lets the effect depend on the
   * request it reads instead of naming inputs its body never touches - and it
   * still re-runs exactly when any of them changes, because `useMemo` keeps
   * `projects`' identity comparison rather than a lossy summary like a length.
   */
  const membershipRequest = useMemo(
    () => ({ botName, membershipRefresh, projects }),
    [botName, membershipRefresh, projects],
  );

  /**
   * Which projects this bot belongs to - read once per bot, from the Gateway's
   * crew membership index (`GET /bots/{name}/projects`).
   *
   * Membership is NOT inferred from the conversation list: a bot can have
   * chatted in a project it was never staffed to, and a project can staff a bot
   * that has never spoken there. The aggregated read answers the whole
   * workspace in one request, so selecting a bot does not fan out one presence
   * request per project. Keying the effect by `membershipRequest` re-reads it
   * when the bot changes, when a project is created, deleted or renamed, and
   * when a Retry bumps the token.
   */
  useEffect(() => {
    const requestedBot = membershipRequest.botName;
    if (!requestedBot) return undefined;
    let live = true;
    listBotProjects(requestedBot).then(
      (rows) => {
        if (!live) return;
        setMembership({
          bot: requestedBot,
          projectIds: new Set(rows.map((row) => row.id)),
        });
      },
      (error: unknown) => {
        if (!live) return;
        // A failed read is not an empty membership: keep the set unknown so
        // the rail can say why it has no rows instead of claiming none exist.
        setMembership(null);
        setMembershipError({ bot: requestedBot, message: errMsg(error) });
      },
    );
    return () => {
      live = false;
    };
  }, [membershipRequest]);

  const membershipForBot =
    botName && membership && membership.bot === botName
      ? membership.projectIds
      : null;
  const membershipMessage =
    botName && membershipError && membershipError.bot === botName
      ? membershipError.message
      : null;
  const membershipPending =
    Boolean(botName) && membershipForBot === null && membershipMessage === null;

  // The rail initially renders six projects. Read crew presence only for the
  // expanded rows in that visible slice; fetching every project's roster and
  // full conversation history on each chat load caused hundreds of requests
  // for large workspaces. Bot membership no longer needs every roster: the
  // aggregated `/bots/{name}/projects` read above answers it in one request.
  const projectsToRead = useMemo(() => {
    const visible = showAllProjects ? projects : projects.slice(0, SIDEBAR_ROW_LIMIT);
    return visible.filter((project) => project.id === activeProjectId || expandedProjects[project.id]);
  }, [activeProjectId, expandedProjects, projects, showAllProjects]);

  const landRows = useCallback((read: AsyncRead<ProjectRailRow[]>) => {
    if (read.state === "ok") {
      setRows(read.value);
      setRowsError(null);
    } else if (read.state === "error") {
      setRowsError(read.reason);
    }
  }, []);

  // Refresh-driven re-read: the spinner is an event-caused update.
  const refreshRows = useCallback(async () => {
    const generation = ++generationRef.current;
    setRefreshing(true);
    await settleRead(
      () => readProjectRailRows(projectsToRead, botName),
      () => generationRef.current !== generation,
      landRows,
    );
    if (generationRef.current === generation) setRefreshing(false);
  }, [botName, projectsToRead, landRows]);

  const noProjects = projects.length === 0;
  // Rows read under a project list that no longer exists are hidden by the
  // per-project join below and by the derived error, so an empty list needs no
  // render-time state reset.

  useEffect(() => {
    if (noProjects) return undefined;
    let live = true;
    const generation = ++generationRef.current;
    void settleRead(
      () => readProjectRailRows(projectsToRead, botName),
      () => !live || generationRef.current !== generation,
      landRows,
    );
    return () => {
      live = false;
    };
  }, [noProjects, projectsToRead, botName, landRows]);

  // Keep active project expanded. This is a prop-change adjustment, derived
  // during render (React's documented pattern) instead of an effect.
  const [lastActiveProjectId, setLastActiveProjectId] = useState(activeProjectId);
  if (lastActiveProjectId !== activeProjectId) {
    setLastActiveProjectId(activeProjectId);
    if (activeProjectId) {
      setExpandedProjects((prev) => ({ ...prev, [activeProjectId]: true }));
    }
  }

  const groups = groupConversations(threads, projects);

  // One row per bot, for BOTH the inline list and the dropdown below. The raw
  // roster can carry the same bot twice (it is assembled from the bot registry
  // plus a crew-membership read), which rendered as the same specialist listed
  // twice with two rows both claiming the selection. De-duplicating here rather
  // than in each surface is what keeps the two from disagreeing about how many
  // bots there are.
  const rosterBots = useMemo(() => dedupeBots(bots), [bots]);

  const presence = activeBot
    ? botPresence(activeBot)
    : {
        state: "unrecorded" as const,
        label: `${DEFAULT_AGENT_NAME} auto-routes`,
        raw: null,
      };

  const loadedConversationCounts = useMemo(
    () => countLoadedProjectConversations(threads),
    [threads],
  );
  const projectRows = projects.map((project) => {
    const row = railRowFor(rows ?? [], project.id);
    return {
      ...row,
      // The rail's already-loaded thread set is the count source. This lets
      // collapsed projects render an honest count without fetching crew data.
      conversationCount: loadedConversationCounts.get(project.id) ?? 0,
      conversationError: null,
    };
  });

  /**
   * This bot's projects, from membership alone.
   *
   * The previous filter also admitted any project where the bot had a loaded
   * conversation. Chat history is not membership - a bot can speak in a
   * project it was never staffed to - and it made the "bot" scope list every
   * project the bot had ever talked in. An unread membership yields no rows,
   * never all of them; the section below says which state it is in.
   */
  const botProjects = scopeProjectsToBot(projects, botName, membershipForBot);
  const botProjectIds = new Set(botProjects.map((project) => project.id));
  const botProjectRows = projectRows.filter((row) =>
    botProjectIds.has(row.projectId),
  );

  const displayedProjectRows =
    projectScope === "bot" ? botProjectRows : projectRows;

  // A fixed number of rows, then a manual `Show more` / `Show fewer`.
  // The cap used to be the *only* defence against an unscrollable sidebar —
  // Projects alone owned the scroll budget, so expanding Standalone pushed it
  // out of a container that could not scroll. With the scroll region fixed the
  // cap is back to being a plain display setting: expand it and everything,
  // footer included, is reachable by scrolling.
  const visibleProjects = showAllProjects
    ? displayedProjectRows
    : displayedProjectRows.slice(0, SIDEBAR_ROW_LIMIT);
  const hiddenProjects = displayedProjectRows.length - visibleProjects.length;

  const standalone = groups.standalone.items;
  const visibleStandalone = showAllStandalone
    ? standalone
    : standalone.slice(0, SIDEBAR_ROW_LIMIT + standaloneGrowth);
  const hiddenStandalone = standalone.length - visibleStandalone.length;

  /**
   * Today / Yesterday / Earlier headings for the visible standalone rows.
   *
   * The rows keep their existing single `.map` (the roster retention contract
   * pins it); this only answers "which row starts a new age group", so a
   * heading is inserted before the first row of each bucket. Plain
   * derivations, not manual memos: the row groups have no stable identity to
   * memoize on, and the compiler preserves nothing it cannot prove.
   */
  const standaloneAgeGroups = groupThreadsByAge(visibleStandalone);
  const ageHeadingByThread = (() => {
    const headings = new Map<string, string>();
    for (const group of standaloneAgeGroups) {
      const first = group.items[0];
      if (first) headings.set(first.thread_id, group.label);
    }
    return headings;
  })();

  /**
   * Grow the list when its end scrolls into view.
   *
   * A no-op where IntersectionObserver is unavailable (or during a static
   * render): the manual Show more button below stays the complete fallback.
   */
  useEffect(() => {
    const node = loadMoreRef.current;
    if (!node || showAllStandalone || hiddenStandalone === 0) return;
    if (typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        setStandaloneGrowth(
          (current) =>
            nextGrowCount(SIDEBAR_ROW_LIMIT + current, standalone.length) -
            SIDEBAR_ROW_LIMIT,
        );
      },
      { rootMargin: "120px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [showAllStandalone, hiddenStandalone, standalone.length]);

  const toggleProjectExpand = (id: string, e?: React.MouseEvent) => {
    if (e) e.stopPropagation();
    setExpandedProjects((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const currentBotDisplayName = activeBot
    ? botDisplayName(activeBot)
    : DEFAULT_AGENT_NAME;

  return (
    <div
      className="flex flex-col select-none divide-y divide-border/40"
      data-shell="bot-workspace"
    >
      {/* ── 1. Roster summary ───────────────────────────────────────────
          The scrolling "AI Agents (N)" profile list was removed here. It
          duplicated the agent selector that already exists directly below
          (BotDropdownMenu), so the rail showed the same choice twice: once as
          a scrollable list with its own scrollbar and once as the dropdown
          card. Two selectors for one decision is a defect even when they
          agree, and here they did not have to: the list was a fixed-height
          scroller, so a long roster was reachable only by scrolling a nested
          pane inside an already-scrolling sidebar.

          BotDropdownMenu is a complete replacement, not a subset: it carries
          its own default-agent row (onSelectBot(null), "Auto-routes") and one row
          per de-duplicated bot, so nothing became unreachable by removing the
          list. The measured count stays, because the count is real data - what
          was removed is the duplicate way of choosing, not the information. */}
      <section className="px-3 py-2 bg-card/10">
        {/* `min-h-6` below: measured 231x16, a 16px-tall click target. */}
        <button
          type="button"
          onClick={() => onOpenView("bots")}
          className="w-full min-h-6 flex items-center justify-between gap-2 text-xs text-muted-foreground hover:text-primary transition-colors cursor-pointer"
        >
          <span className="flex items-center gap-1.5 min-w-0">
            <Sparkles className="size-3.5 text-primary shrink-0" />
            <span className="truncate">
              {bots.length > 0
                ? `${bots.length} agent${bots.length === 1 ? "" : "s"} available`
                : "No agents reported"}
            </span>
          </span>
          <span className="shrink-0 text-[11px] font-medium">
            All profiles →
          </span>
        </button>
      </section>

      {/* ── 2. Current Agent Card & Primary New Chat ──────────────────── */}
      <section data-lion-pet-keepout="" className="p-3 bg-card/30 space-y-2">
        <BotDropdownMenu
          bots={rosterBots}
          activeBot={activeBot}
          onSelectBot={onSelectBot}
          onNewConversation={() => onNewConversation(null)}
          onNewProject={() => setCreating(true)}
          onViewConversations={() => setStandaloneCollapsed(false)}
          onViewProjects={() => {
            setProjectsCollapsed(false);
            setProjectScope("bot");
          }}
          onOpenSettings={() => onOpenView("bots")}
          onOpenView={onOpenView}
        >
          <div className="flex items-center justify-between gap-2 p-2.5 rounded-xl border border-border/70 bg-card/70 hover:bg-card hover:border-primary/40 transition-all cursor-pointer group elev-1">
            <div className="flex items-center gap-2.5 min-w-0">
              {activeBot ? (
                <div className="size-8 rounded-lg bg-primary/10 text-primary flex items-center justify-center font-bold text-sm shrink-0 border border-primary/20">
                  {activeBot.avatar || <Code2 className="size-4" />}
                </div>
              ) : (
                <div className="size-8 rounded-lg bg-primary/10 text-primary flex items-center justify-center shrink-0 border border-primary/20">
                  <img src={DEFAULT_AGENT_AVATAR} alt="" className="size-8 rounded-md object-cover" />
                </div>
              )}
              <div className="min-w-0">
                <span className="block truncate text-xs font-semibold text-foreground group-hover:text-primary transition-colors">
                  {currentBotDisplayName}
                </span>
                <div className="flex items-center gap-1.5 mt-0.5">
                  <PresenceDot view={presence} />
                  <span className="text-[11px] font-medium text-muted-foreground">
                    {presenceLabel(presence.state)}
                  </span>
                  <span className="text-[11px] text-muted-foreground truncate">
                    {activeBot ? activeBot.role : "Autonomous Supervisor"}
                  </span>
                </div>
              </div>
            </div>

            <div className="flex items-center gap-1 text-muted-foreground group-hover:text-foreground shrink-0">
              <ChevronDown className="size-3.5" />
            </div>
          </div>
        </BotDropdownMenu>

        {/* Primary "+ New Conversation" Button (direct with selected bot) */}
        <button
          type="button"
          onClick={() => onNewConversation(null)}
          className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl bg-primary text-primary-foreground font-semibold text-xs hover:opacity-95 transition-opacity shadow-xs cursor-pointer"
          title={`Start a new conversation with ${currentBotDisplayName}`}
        >
          <Plus className="size-4" />
          <span>New Conversation</span>
        </button>
      </section>

      {/* ── 3. Standalone Conversations (Outside Any Project) ────────── */}
      <section
        data-lion-pet-keepout=""
        className="p-3 space-y-1.5"
        aria-label="Standalone conversations"
      >
        <div className="flex items-center justify-between pb-0.5 px-0.5">
          {/* `min-h-6` below: these group headers measured 99x16 and 81x16. */}
          <button
            type="button"
            onClick={() => setStandaloneCollapsed((v) => !v)}
            className="min-h-6 text-xs font-semibold text-foreground hover:text-primary flex items-center gap-1.5 cursor-pointer transition-colors"
          >
            <MessageSquare className="size-3.5 text-primary" />
            <span>Standalone</span>
            {standalone.length > 0 && (
              <span className="text-[11px] text-muted-foreground font-normal">
                ({standalone.length})
              </span>
            )}
            {standaloneCollapsed ? (
              <ChevronDown className="size-3 text-muted-foreground" />
            ) : (
              <ChevronUp className="size-3 text-muted-foreground" />
            )}
          </button>
          {/* `min-h-6 min-w-6` below: these icon buttons measured 22x22 and 20x20.
              A `p-1` box around a 14px icon is not a comfortable click target. */}
          <button
            type="button"
            onClick={() => onNewConversation(null)}
            className="p-1 min-h-6 min-w-6 inline-flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted/60 transition-colors cursor-pointer"
            title="Start standalone conversation"
            aria-label="Start standalone conversation"
          >
            <Plus className="size-3.5" />
          </button>
        </div>

        {!standaloneCollapsed && (
          standalone.length === 0 ? (
              threadsError ? (
                <ThreadListFailure
                  message={threadsError}
                  onRetry={onRetryThreads}
                />
              ) : threadsLoading ? (
                <output className="block px-2 py-2 text-[11px] text-muted-foreground italic">
                  Reading conversations…
                </output>
              ) : (
                <p className="px-2 py-2 text-[11px] text-muted-foreground italic">
                  No standalone chats with {currentBotDisplayName} yet. Use the
                  + above or New Conversation to start one.
                </p>
              )
            ) : (
              <div className="space-y-0.5 mt-1">
                {visibleStandalone.map((thread) => {
                  const isActive = thread.thread_id === activeThreadId;
                  const title = threadTitle({ ...thread });
                  const heading = ageHeadingByThread.get(thread.thread_id);
                  const isPinned = pinnedThreadIds.includes(thread.thread_id);

                  return (
                    <React.Fragment key={thread.thread_id}>
                      {/* Sticky age heading: the list is grouped by when the
                          conversation last moved, and the heading stays at the
                          top of the roster scroller while its group is read. */}
                      {heading && (
                        <div
                          data-age-heading={heading}
                          className="sticky top-0 z-[1] -mx-3 mb-0.5 bg-card px-5 py-1 text-[11px] font-semibold uppercase tracking-wide text-muted-foreground"
                        >
                          {heading}
                        </div>
                      )}
                      <ThreadRow
                        thread={thread}
                        title={title}
                        active={isActive}
                        pinned={isPinned}
                        onSelectThread={onSelectThread}
                        onTogglePin={onTogglePin}
                      />
                    </React.Fragment>
                  );
                })}

                {/* Grow-on-scroll sentinel: when the end of the list enters the
                    viewport, the next page is revealed. The manual Show more
                    control below stays as the complete fallback (and the only
                    one where IntersectionObserver is unavailable). */}
                {hiddenStandalone > 0 && !showAllStandalone && (
                  <div ref={loadMoreRef} aria-hidden="true" className="h-px" />
                )}

                {hiddenStandalone > 0 ? (
                  <button
                    type="button"
                    onClick={() => setShowAllStandalone(true)}
                    className="w-full text-left min-h-6 text-[11px] text-primary hover:underline px-2 py-0.5 font-medium cursor-pointer"
                  >
                    Show {pluralCount(hiddenStandalone, "more chat")}...
                  </button>
                ) : showAllStandalone &&
                  standalone.length > SIDEBAR_ROW_LIMIT ? (
                  <button
                    type="button"
                    onClick={() => {
                      setShowAllStandalone(false);
                      setStandaloneGrowth(0);
                    }}
                    className="w-full text-left min-h-6 text-[11px] text-muted-foreground hover:text-foreground px-2 py-0.5 cursor-pointer"
                  >
                    Show fewer
                  </button>
                ) : null}
              </div>
            )
        )}
      </section>

      {/* ── 4. Projects & Nested Project Conversations ───────────────── */}
      <section
        data-lion-pet-keepout=""
        className="p-3 space-y-1.5"
        aria-label="Projects"
      >
        <div className="flex items-center justify-between pb-0.5 px-0.5">
          {/* `min-h-6` below: measured 81x16. */}
          <button
            type="button"
            onClick={() => setProjectsCollapsed((v) => !v)}
            className="min-h-6 text-xs font-semibold text-foreground hover:text-primary flex items-center gap-1.5 cursor-pointer transition-colors"
          >
            <Folder className="size-3.5 text-primary" />
            <span>Projects</span>
            {displayedProjectRows.length > 0 && (
              <span className="text-[11px] text-muted-foreground font-normal">
                ({displayedProjectRows.length})
              </span>
            )}
            {projectsCollapsed ? (
              <ChevronDown className="size-3 text-muted-foreground" />
            ) : (
              <ChevronUp className="size-3 text-muted-foreground" />
            )}
          </button>
          <div className="flex items-center gap-1">
            {/* `min-h-6 min-w-6` below: measured 20x20. */}
            <button
              type="button"
              onClick={() => setCreating(true)}
              className="p-1 min-h-6 min-w-6 inline-flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted/60 transition-colors cursor-pointer"
              title={`Create project for ${currentBotDisplayName}`}
              aria-label="Create new project"
            >
              <Plus className="size-3.5" />
            </button>
            <button
              type="button"
              onClick={() => {
                setMembershipRefresh((count) => count + 1);
                void refreshRows();
              }}
              disabled={refreshing}
              className="p-1 min-h-6 min-w-6 inline-flex items-center justify-center rounded-md text-muted-foreground hover:text-foreground hover:bg-muted/60 transition-colors disabled:opacity-40 cursor-pointer"
              title="Refresh projects and counts"
              aria-label="Refresh projects and counts"
            >
              <RefreshCw
                className={`size-3 ${refreshing || membershipPending ? "animate-spin" : ""}`}
              />
            </button>
            <button
              type="button"
              onClick={() => onOpenView("projects")}
              className="min-h-6 inline-flex items-center text-[11px] text-muted-foreground hover:text-primary font-medium pl-1 cursor-pointer"
              title="Manage all projects"
            >
              Manage
            </button>
          </div>
        </div>

        {/* Project Scope Filter Pills (Bot vs All) */}
        {!projectsCollapsed &&
          botName &&
          membershipForBot !== null &&
          botProjectRows.length < projectRows.length && (
            <div className="flex items-center gap-1 px-1 py-1">
              <button
                type="button"
                onClick={() => setProjectScope("bot")}
                className={`px-2 py-0.5 rounded-md text-[11px] font-medium transition-colors cursor-pointer ${
                  projectScope === "bot"
                    ? "bg-primary/20 text-primary font-semibold"
                    : "text-muted-foreground hover:text-foreground hover:bg-muted/50"
                }`}
              >
                {currentBotDisplayName} ({botProjectRows.length})
              </button>
              <button
                type="button"
                onClick={() => setProjectScope("all")}
                className={`px-2 py-0.5 rounded-md text-[11px] font-medium transition-colors cursor-pointer ${
                  projectScope === "all"
                    ? "bg-primary/20 text-primary font-semibold"
                    : "text-muted-foreground hover:text-foreground hover:bg-muted/50"
                }`}
              >
                All Projects ({projectRows.length})
              </button>
            </div>
          )}

        {rowsError && (
          <p className="px-1 text-[11px] text-destructive" role="alert">
            Refresh failed: {rowsError}{" "}
            <button
              type="button"
              onClick={() => void refreshRows()}
              className="min-h-6 font-semibold text-primary hover:underline"
            >
              Retry
            </button>
          </p>
        )}

        {!projectsCollapsed && (
          displayedProjectRows.length === 0 ? (
              botName && projectScope === "bot" && membershipMessage ? (
                <div
                  className="px-2 py-3 rounded-xl border border-dashed border-destructive/40 text-center space-y-1.5"
                  role="alert"
                >
                  <p className="text-[11px] text-destructive">
                    Could not read {currentBotDisplayName}&apos;s projects.{" "}
                    {membershipMessage}
                  </p>
                  <button
                    type="button"
                    onClick={() => setMembershipRefresh((count) => count + 1)}
                    className="min-h-6 inline-flex items-center gap-1 text-[11px] text-primary hover:underline font-medium cursor-pointer"
                  >
                    Retry
                  </button>
                </div>
              ) : botName && projectScope === "bot" && membershipPending ? (
                <output className="block px-2 py-2 text-[11px] text-muted-foreground italic">
                  Reading {currentBotDisplayName}&apos;s projects…
                </output>
              ) : (
                <div className="px-2 py-3 rounded-xl border border-dashed border-border/70 text-center space-y-1.5">
                  <p className="text-[11px] text-muted-foreground italic">
                    {botName
                      ? `No projects for ${currentBotDisplayName} yet`
                      : "No projects yet"}
                  </p>
                  <button
                    type="button"
                    onClick={() => setCreating(true)}
                    className="min-h-6 inline-flex items-center gap-1 text-[11px] text-primary hover:underline font-medium cursor-pointer"
                  >
                    <Plus className="size-3" /> Create a project
                  </button>
                </div>
              )
            ) : (
              <div className="space-y-1 mt-1">
                {visibleProjects.map((row) => {
                  const project =
                    projects.find((p) => p.id === row.projectId) ?? null;
                  const isSelected = row.projectId === activeProjectId;
                  const isExpanded = Boolean(expandedProjects[row.projectId]);
                  const count = row.conversationCount;
                  const projGroup = groups.projects.find(
                    (g) => g.projectId === row.projectId,
                  );
                  const projThreads = projGroup ? projGroup.items : [];

                  return (
                    <div
                      key={row.projectId}
                      className="rounded-xl transition-colors"
                    >
                      {/* Project Row Header */}
                      <div
                        className={`group flex items-center justify-between gap-1.5 px-2 py-1.5 rounded-lg text-xs transition-colors ${
                          isSelected
                            ? "bg-primary/10 border border-primary/30 text-primary font-semibold"
                            : "hover:bg-muted/60 text-muted-foreground hover:text-foreground"
                        }`}
                      >
                        <button
                          type="button"
                          onClick={(e) => toggleProjectExpand(row.projectId, e)}
                          className="inline-flex size-6 -m-2 items-center justify-center rounded text-muted-foreground hover:text-foreground transition-colors shrink-0 cursor-pointer"
                          title={
                            isExpanded
                              ? "Collapse project conversations"
                              : "Expand project conversations"
                          }
                        >
                          {isExpanded ? (
                            <ChevronDown className="size-3 text-primary" />
                          ) : (
                            <ChevronRight className="size-3" />
                          )}
                        </button>

                        <button
                          type="button"
                          onClick={() => {
                            toggleProjectExpand(row.projectId);
                          }}
                          className="flex items-center gap-1.5 min-w-0 flex-1 min-h-6 text-left cursor-pointer"
                          title={`Project: ${project?.name || row.projectId}`}
                        >
                          {isExpanded ? (
                            <FolderOpen
                              className={`size-3.5 shrink-0 ${isSelected ? "text-primary" : "text-muted-foreground"}`}
                            />
                          ) : (
                            <Folder
                              className={`size-3.5 shrink-0 ${isSelected ? "text-primary" : "text-muted-foreground"}`}
                            />
                          )}
                          <span className="truncate">
                            {project?.name || row.projectId}
                          </span>
                        </button>

                        <div className="flex items-center gap-1 shrink-0">
                          {/* Measured count badge */}
                          <span
                            className={`text-[11px] px-1.5 py-0.2 rounded-full tabular-nums ${
                              isSelected
                                ? "bg-primary/20 text-primary font-bold"
                                : "bg-muted text-muted-foreground"
                            }`}
                            title={
                              count !== null
                                ? `${count} loaded conversations in this project`
                                : "Conversation count unknown"
                            }
                          >
                            {count !== null ? count : "—"}
                          </span>

                          {/* Start a conversation in THIS project, without first
                              expanding the row. The expanded panel already
                              offered "New in Project", but reaching it meant two
                              clicks on a collapsed row, while the Standalone
                              group has had a one-click "+" on its header all
                              along - so the same action cost different numbers
                              of clicks depending on where the conversation
                              belonged. This is that control, for parity. */}
                          <button
                            type="button"
                            onClick={() => onNewConversation(row.projectId)}
                            className="p-1.5 rounded text-muted-foreground hover:text-primary transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring/60 [@media(pointer:fine)]:opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                            title={`Start a new conversation in ${project?.name || row.projectId}`}
                            aria-label={`New conversation in ${project?.name || row.projectId}`}
                          >
                            <Plus className="size-3" />
                          </button>

                          {/* Project Options Menu using ProjectDropdownMenu */}
                          {/*
                            Navigation only. Every handler below used to call
                            `onPickProject` first, which is `moveThread` on the
                            active conversation: opening a project's tasks
                            moved the chat into that project as a side effect
                            nobody asked for and no label mentioned. Each one
                            now goes to a real project-scoped destination
                            instead.
                          */}
                          <ProjectDropdownMenu
                            project={project}
                            projects={projects}
                            projectThreads={projThreads}
                            activeThreadId={activeThreadId}
                            onSwitchProject={onPickProject}
                            onNewConversation={(id) => onNewConversation(id)}
                            onSelectThread={onSelectThread}
                            {...(onOpenProjectDetails ? { onOpenDetails: onOpenProjectDetails } : {})}
                            onOpenOverview={() => onOpenProjectDetails?.(row.projectId)}
                            onOpenFiles={undefined}
                            onOpenTasks={
                              onOpenProjectBoard
                                ? () => onOpenProjectBoard(row.projectId)
                                : undefined
                            }
                            onOpenKnowledge={() => onOpenProjectDetails?.(row.projectId, "memory")}
                            onOpenSettings={() => onOpenProjectDetails?.(row.projectId)}
                            hideFiles
                            onOpenView={onOpenView}
                            triggerClassName="p-1.5 rounded text-muted-foreground hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/60 opacity-60 group-hover:opacity-100 transition-opacity"
                          >
                            {/* The trigger is an icon, not text, so the
                                accessible name has to be supplied here. The
                                wrapper is a `role="button"` element, so this
                                must NOT be a real button: nesting one inside
                                another is invalid HTML, drops the inner one
                                out of the accessibility tree in several
                                screen readers, and makes activation
                                ambiguous. `aria-hidden` keeps the glyph from
                                being announced twice while the wrapper
                                carries the name. Styling moved up to
                                `triggerClassName`, since the element that used
                                to own it is gone. */}
                            <MoreHorizontal
                              className="size-3"
                              aria-hidden="true"
                            />
                          </ProjectDropdownMenu>
                        </div>
                      </div>

                      {/* ── Hierarchical Nested Project Conversations ───────── */}
                      {isExpanded && (
                        <div className="ml-4 pl-2 border-l-2 border-primary/20 space-y-0.5 my-1 pt-0.5">
                          {/* New inside project button & quick links */}
                          <div className="flex items-center justify-between gap-1 pr-1">
                            <button
                              type="button"
                              onClick={() => onNewConversation(row.projectId)}
                              className="flex items-center gap-1.5 px-2 py-1 rounded-md text-left text-[11px] text-primary hover:bg-primary/10 transition-colors font-medium cursor-pointer"
                              title="Start new conversation in this project"
                            >
                              <Plus className="size-3 shrink-0" />
                              <span>New in Project</span>
                            </button>
                          {/*
                            Quick links for the expanded row. This is navigation:
                            it may not touch the active conversation, which the
                            previous `onPickProject` call before it did (it moved
                            the current chat into this project purely so the
                            view that opened next would have something to
                            show). Tasks lands on the board already filtered to
                            this project; Files had no equivalent real
                            destination — the Gateway has no project-scoped
                            files read — so it is withheld rather than served by
                            relocating the chat.
                          */}
                          <div className="flex items-center gap-1 text-[11px] text-muted-foreground">
                            {onOpenProjectBoard && (
                              <button
                                type="button"
                                onClick={() => onOpenProjectBoard(row.projectId)}
                                className="hover:text-primary transition-colors cursor-pointer"
                                title="This project's board"
                              >
                                Tasks
                              </button>
                            )}
                          </div>
                          </div>

                          {/* Who is on this project.
                              Presence is read when this row is expanded (or
                              when bot scope needs every project's membership),
                              so this renders a fact already fetched for the
                              current view without an additional request.

                              The three states are kept apart on purpose.
                              `members === null` means the read did not answer,
                              which is NOT the same as nobody being attached -
                              rendering that as an empty crew would claim the
                              server measured zero. `[]` is a real zero. */}
                          <div className="px-2 py-1">
                            <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                              <Users className="size-2.5 shrink-0 opacity-70" />
                              <span className="font-medium">Agents</span>
                            </div>
                            {row.members === null ? (
                              <span
                                className="block mt-0.5 text-[11px] italic text-muted-foreground/80"
                                title={row.crewError ?? undefined}
                              >
                                {row.crewError
                                  ? "Crew not read."
                                  : "Crew not reported."}
                              </span>
                            ) : row.members.length === 0 ? (
                              <span className="block mt-0.5 text-[11px] italic text-muted-foreground/80">
                                No agents attached to this project.
                              </span>
                            ) : (
                              <ul className="mt-0.5 space-y-0.5">
                                {row.members.map((member) => (
                                  /*
                                    The rail's Agents list is a project UI, so a
                                    name here reaches that agent's own page
                                    rather than sitting as text beside a project
                                    that already links to it.
                                  */
                                  <li key={member} className="text-[11px] text-muted-foreground">
                                    <Link
                                      href={`/bots/${encodeURIComponent(member)}`}
                                      className="flex items-center gap-1.5 hover:text-primary transition-colors truncate"
                                      title={`Open ${member}'s full profile: soul, capabilities, skills, model and performance`}
                                    >
                                      <span className="size-1.5 rounded-full bg-muted-foreground/40 shrink-0" />
                                      <span className="truncate">{member}</span>
                                    </Link>
                                  </li>
                                ))}
                              </ul>
                            )}
                          </div>

                          {projThreads.length === 0 ? (
                            threadsError ? (
                              <ThreadListFailure
                                message={threadsError}
                                onRetry={onRetryThreads}
                              />
                            ) : threadsLoading ? (
                              <output className="block px-2 py-1 text-[11px] text-muted-foreground italic">
                                Reading conversations…
                              </output>
                            ) : (
                              <span className="block px-2 py-1 text-[11px] text-muted-foreground italic">
                                {row.conversationCount === null ? (
                                  // The count read did not answer, so nothing is
                                  // known about this project - not even whether the
                                  // agent has conversations here.
                                  "Conversations not reported."
                                ) : row.conversationCount > 0 ? (
                                  // THE FIX. This row's list is built from the
                                  // BOT-FILTERED thread set, while the badge counts
                                  // the whole project. A project with three
                                  // conversations and none of them this agent's
                                  // used to read "No conversations in this project
                                  // yet" - which is false, and contradicted the
                                  // badge two inches above it. Say what is actually
                                  // true: the project has some, this agent has none.
                                  <>
                                    {row.conversationCount} in this project, none
                                    with {currentBotDisplayName} yet.
                                  </>
                                ) : (
                                  "No loaded conversations for this project."
                                )}
                              </span>
                            )
                          ) : (
                            projThreads.map((thread) => {
                              const isCurrent =
                                thread.thread_id === activeThreadId;
                              const title = threadTitle({ ...thread });

                              return (
                                <ThreadRow
                                  key={thread.thread_id}
                                  thread={thread}
                                  title={title}
                                  active={isCurrent}
                                  pinned={pinnedThreadIds.includes(
                                    thread.thread_id,
                                  )}
                                  dense
                                  onSelectThread={onSelectThread}
                                  onTogglePin={onTogglePin}
                                />
                              );
                            })
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}

                {/* Manual list maintenance: a fixed number of rows shown,
                    then the operator's own decision about the rest. */}
                {hiddenProjects > 0 ? (
                  <button
                    type="button"
                    onClick={() => setShowAllProjects(true)}
                    className="w-full text-left min-h-6 text-[11px] text-primary hover:underline px-2 py-0.5 font-medium cursor-pointer"
                  >
                    Show {pluralCount(hiddenProjects, "more project")}...
                  </button>
                ) : showAllProjects &&
                  displayedProjectRows.length > SIDEBAR_ROW_LIMIT ? (
                  <button
                    type="button"
                    onClick={() => setShowAllProjects(false)}
                    className="w-full text-left min-h-6 text-[11px] text-muted-foreground hover:text-foreground px-2 py-0.5 cursor-pointer"
                  >
                    Show fewer
                  </button>
                ) : null}
              </div>
            )
        )}
      </section>

      {creating && (
        <NewProjectDialog
          botName={botName}
          botDisplayName={activeBot ? botDisplayName(activeBot) : null}
          onClose={() => setCreating(false)}
          onCreated={() => {
            setCreating(false);
            onProjectsChanged();
          }}
        />
      )}
    </div>
  );
}

/**
 * One conversation row, shared by the standalone list and the rows nested
 * under a project.
 *
 * Both lists used to grow their own markup: the standalone row had a pin
 * action, the project-nested row had none at all, and a pinned row looked
 * different from an unpinned one. One component means the actions, their
 * names and their keyboard behaviour cannot drift between the two.
 *
 * The row's own menu offers only what the Gateway actually serves:
 *
 *   - Rename: `PATCH /api/threads/{id}` with a top-level `title`.
 *   - Delete: `DELETE /api/threads/{id}`, behind `ConfirmDialog` because it
 *     removes the conversation's history.
 *
 * There is no Archive item because there is no thread archive route:
 * `qa/endpoint-manifest.json` lists archive endpoints for bots, companies and
 * projects, but none under `/api/threads`. Offering one would be a control
 * that cannot do what its label says.
 */
function ThreadRow(props: {
  thread: Thread;
  title: string;
  active: boolean;
  pinned: boolean;
  dense?: boolean;
  onSelectThread: (threadId: string) => void;
  onTogglePin?: ((threadId: string) => void) | undefined;
}) {
  const {
    thread,
    title,
    active,
    pinned,
    dense = false,
    onSelectThread,
    onTogglePin,
  } = props;
  const { onThreadsChanged } = useContext(ThreadRowActionsContext);
  const [menuOpen, setMenuOpen] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [draftTitle, setDraftTitle] = useState(title);
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [localTitle, setLocalTitle] = useState<string | null>(null);
  const [removed, setRemoved] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const renameInputId = useId();

  const displayTitle = localTitle ?? title;

  const closeMenu = useCallback(() => {
    setMenuOpen(false);
    setActionError(null);
  }, []);

  const cancelRename = () => {
    setRenaming(false);
    setActionError(null);
  };

  useFloatingMenu(rootRef, rootRef, {
    open: menuOpen,
    setOpen: setMenuOpen,
    onClose: closeMenu,
    focusTriggerOnEscape: true,
  });

  if (removed) return null;

  const saveRename = async () => {
    const next = draftTitle.trim();
    if (!next) {
      setActionError("A conversation needs a name.");
      return;
    }
    if (next === displayTitle) {
      cancelRename();
      return;
    }
    setSaving(true);
    setActionError(null);
    try {
      await renameConversationTitle(thread.thread_id, next);
    } catch (error) {
      setActionError(`The conversation was not renamed. ${errMsg(error)}`);
      setSaving(false);
      return;
    }
    setLocalTitle(next);
    let localError: string | null = null;
    try {
      await upsertLocalThread({
        ...thread,
        title: next,
        updated_at: new Date().toISOString(),
      });
    } catch (error) {
      localError = errMsg(error);
    }
    setSaving(false);
    if (localError) {
      setActionError(
        `Renamed on the server, but the local copy was not updated. ${localError}`,
      );
    } else {
      setRenaming(false);
    }
    onThreadsChanged?.();
  };

  const confirmDelete = async () => {
    try {
      await deleteThread(thread.thread_id);
      await removeLocalThread(thread.thread_id);
    } catch (error) {
      throw new Error(`The conversation was not deleted. ${errMsg(error)}`);
    }
    setRemoved(true);
    setDeleteOpen(false);
    setMenuOpen(false);
    onThreadsChanged?.();
  };

  return (
    <div ref={rootRef} className="group/thread" data-thread-row={thread.thread_id}>
      <div className="flex items-center gap-0.5">
        <button
          data-thread-id={thread.thread_id}
          type="button"
          onClick={() => onSelectThread(thread.thread_id)}
          aria-current={active ? "page" : undefined}
          className={
            dense
              ? `min-w-0 flex-1 flex items-center justify-between gap-1.5 px-2 py-1 rounded-md text-left text-[11px] transition-colors cursor-pointer ${
                  active
                    ? "bg-primary text-primary-foreground font-semibold elev-1"
                    : "text-muted-foreground hover:text-foreground hover:bg-muted/50"
                }`
              : `min-w-0 flex-1 flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-left text-xs transition-colors cursor-pointer ${
                  active
                    ? "bg-primary text-primary-foreground font-semibold elev-1"
                    : "hover:bg-muted/60 text-muted-foreground hover:text-foreground"
                }`
          }
        >
          <div
            className={`flex items-center min-w-0 ${dense ? "gap-1.5 flex-1" : "gap-2"}`}
          >
            <MessageSquare
              aria-hidden="true"
              className={`shrink-0 ${dense ? "size-2.5 opacity-70" : "size-3"} ${
                active
                  ? "text-primary-foreground"
                  : "text-muted-foreground"
              }`}
            />
            <span className="truncate">{displayTitle}</span>
          </div>
        </button>

        {onTogglePin && (
          <button
            type="button"
            onClick={() => onTogglePin(thread.thread_id)}
            aria-pressed={pinned}
            aria-label={`${pinned ? "Unpin" : "Pin"} ${displayTitle}`}
            title={
              pinned
                ? "Unpin this conversation"
                : "Pin this conversation to the top of the roster"
            }
            className={`p-1 min-h-6 min-w-6 inline-flex items-center justify-center rounded-md transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring/60 ${
              pinned
                ? "text-primary hover:bg-primary/10"
                : "text-muted-foreground opacity-60 group-hover/thread:opacity-100 focus-visible:opacity-100 hover:text-foreground hover:bg-muted/60"
            }`}
          >
            <Star
              className={`size-3 ${pinned ? "fill-current" : ""}`}
              aria-hidden="true"
            />
          </button>
        )}

        <button
          type="button"
          onClick={() => {
            setMenuOpen((open) => !open);
            setActionError(null);
          }}
          aria-haspopup="dialog"
          aria-expanded={menuOpen}
          aria-label={`Conversation actions for ${displayTitle}`}
          title="Rename or delete this conversation"
          className={`p-1 min-h-6 min-w-6 inline-flex items-center justify-center rounded-md transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring/60 hover:text-foreground hover:bg-muted/60 ${
            menuOpen
              ? "text-foreground bg-muted/60"
              : "text-muted-foreground opacity-60 group-hover/thread:opacity-100 focus-visible:opacity-100"
          }`}
        >
          <MoreHorizontal className="size-3" aria-hidden="true" />
        </button>
      </div>

      {renaming && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void saveRename();
          }}
          className={`${dense ? "mx-1 mb-1" : "mx-2 mb-1.5"} relative z-[2] space-y-1 rounded-lg border border-border bg-card p-2 elev-3`}
        >
          <label
            htmlFor={renameInputId}
            className="block text-[11px] font-semibold text-muted-foreground"
          >
            Rename conversation
          </label>
          <input
            id={renameInputId}
            value={draftTitle}
            onChange={(event) => setDraftTitle(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                cancelRename();
              }
            }}
            className="w-full rounded-md border border-border bg-background px-2 py-1 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-primary/40"
          />
          <div className="flex items-center gap-1">
            <button
              type="submit"
              disabled={saving}
              className="rounded-md bg-primary px-2 py-1 text-[11px] font-semibold text-primary-foreground disabled:opacity-50"
            >
              {saving ? "Saving…" : "Save"}
            </button>
            <button
              type="button"
              onClick={cancelRename}
              className="rounded-md px-2 py-1 text-[11px] text-muted-foreground hover:bg-muted hover:text-foreground"
            >
              Cancel
            </button>
          </div>
          {actionError && (
            <p role="alert" className="text-[11px] text-destructive">
              {actionError}
            </p>
          )}
        </form>
      )}

      {menuOpen && !renaming && (
        <dialog
          open
          aria-label={`Actions for ${displayTitle}`}
          className={`${dense ? "mx-1 mb-1" : "mx-2 mb-1.5"} relative z-[2] m-0 w-full max-h-none max-w-none rounded-lg border border-border bg-card p-1 elev-3 text-inherit`}
        >
          <button
            type="button"
            onClick={() => {
              setDraftTitle(displayTitle);
              setRenaming(true);
              setMenuOpen(false);
              setActionError(null);
            }}
            className="w-full flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-[11px] text-foreground/85 hover:bg-muted"
          >
            <Pencil
              className="size-3.5 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
            Rename conversation
          </button>
          <button
            type="button"
            onClick={() => {
              setDeleteOpen(true);
              setMenuOpen(false);
            }}
            className="w-full flex items-center gap-2 rounded-md px-2 py-1.5 text-left text-[11px] text-destructive hover:bg-destructive/10"
          >
            <Trash2 className="size-3.5 shrink-0" aria-hidden="true" />
            Delete conversation…
          </button>
        </dialog>
      )}

      {deleteOpen && (
        <ConfirmDialog
          open
          onCancel={() => setDeleteOpen(false)}
          onConfirm={confirmDelete}
          title="Delete conversation?"
          description={`Delete "${displayTitle}"? Its messages are removed from the server and from this computer's archive. This cannot be undone.`}
          confirmLabel="Delete"
          destructive
        />
      )}
    </div>
  );
}

/**
 * A conversation list that could not be read.
 *
 * The rail used to draw its empty groups whether the list was empty or the
 * read had failed, so a Gateway failure read as "you have no chats" - a
 * different and false claim. This keeps the server's reason and offers the
 * owner's retry instead.
 */
function ThreadListFailure(props: {
  message: string;
  onRetry?: (() => void) | undefined;
}) {
  return (
    <div
      role="alert"
      className="mx-1 my-1 rounded-lg border border-dashed border-destructive/40 px-2 py-1.5 text-[11px] text-destructive space-y-1"
    >
      <p>Conversations could not be read. {props.message}</p>
      {props.onRetry && (
        <button
          type="button"
          onClick={props.onRetry}
          className="min-h-6 font-semibold text-primary hover:underline"
        >
          Retry
        </button>
      )}
    </div>
  );
}
