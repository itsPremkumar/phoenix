"use client";

import React, { useCallback, useEffect, useLayoutEffect, useMemo, useState } from "react";
import type { ReactNode, RefObject } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Plus,
  MessageSquare,
  Search,
  PanelLeftClose,
  PanelLeft,
  MoreHorizontal,
  Pencil,
  GitBranch,
  FolderInput,
  Trash2,
  Download,
  Upload,
  FileText,
  Settings,
  Folder,
  FolderSearch,
  ChevronRight,
  ChevronDown,
} from "lucide-react";
import type { Thread } from "@/types/chat";
import type { BotProfile } from "@/types/bots";
import type { WorkspaceView } from "@/lib/workspace-view";
import {
  searchThreads,
  deleteThread,
  branchThread,
  moveThread,
  threadTitle,
} from "@/lib/threads-ext";
import {
  searchLocalMessages,
  removeLocalThread,
  upsertLocalThread,
  historyArchiveStats,
  clearLocalStore,
  type SearchHit,
} from "@/lib/history-store";
import {
  browserStorage,
  readPinnedThreads,
  togglePinnedThread,
  writePinnedThreads,
} from "@/lib/chat-experience";
import { listProjects, type Project } from "@/lib/projects";
import { errMsg } from "@/lib/http";
import { text } from "@/lib/api-envelope";
import { branding } from "@/lib/branding";
import { BrandMark } from "@/components/BrandLogo";
import { ChatShell } from "@/components/chat-shell/ChatShell";
import {
  ThreadRowActionsContext,
  renameConversationTitle,
} from "@/components/chat-shell/BotWorkspaceRail";
import { ChatRoster } from "@/components/chat/ChatRoster";
import dynamic from "@/lib/dynamic";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";
// One source for the build's version: `frontend/package.json` is one of the
// three files `scripts/verify_versions.sh` pins, so the chip cannot drift from
// the release the way the hardcoded `v3.0` it replaced had (the app shipped
// 2.1.0 while the footer claimed 3.0, and support tickets quote whatever this
// says).
import packageJson from "../../package.json";

// Both destructive actions confirm through this dialog, and both open only
// from a click; keeping it out of the entry costs nothing on first paint.
const ConfirmDialog = dynamic(
  () =>
    import("@/components/primitives/overlays/ConfirmDialog").then((m) => ({
      default: m.ConfirmDialog,
    })),
  { loading: () => null },
);

interface ThreadSidebarProps {
  threads: Thread[];
  threadsLoading?: boolean;
  activeThreadId: string | null;
  /** Current bot space (display name) — null = all conversations. */
  scopeLabel: string | null;
  scopeAvatar?: string;
  /** Owner display name per thread (for badges in the all-view). */
  ownerLabel: (t: Thread) => string | null;
  onSelectThread: (id: string) => void;
  onNewChat: () => void;
  onThreadsChanged: () => void;
  onBranchOpened?: (newThreadId: string) => void;
  onExportHistory: () => void | Promise<void>;
  onImportHistory: (f: File) => Promise<string>;
  /** True when the Gateway is reachable — controls honest sync copy. Defaults to true. */
  serverOnline?: boolean;
  onOpenSettings?: () => void;
  /**
   * Render the consolidated agents/chats roster (ChatRoster) in place of the
   * legacy grouped list. The roster owns search, both result lists and the
   * agent/chat body; this sidebar keeps the frame and the history footer.
   */
  roster?: boolean;
  /** The agent roster the roster body lists. */
  bots: BotProfile[];
  activeBot: BotProfile | null;
  projects: Project[];
  /** The project the open conversation belongs to, resolved or not. */
  activeProjectId: string | null;
  onSelectBot: (bot: BotProfile | null) => void;
  /** Open a blank conversation, optionally already scoped to a project. */
  onNewConversation: (projectId: string | null) => void;
  /** Move the open conversation into a project (the rail's project switch). */
  onPickProject: (projectId: string | null) => void;
  onOpenView: (view: WorkspaceView) => void;
  /** Open one project's board, filtered to it. */
  onOpenProjectBoard?: (projectId: string) => void;
  /**
   * Why the conversation list could not be read, or null. The roster shows
   * this reason instead of letting a failed read look like an empty roster.
   */
  threadsError?: string | null;
  /** Re-read the project list. Used by the rail after it creates a project. */
  onProjectsChanged: () => void;
  /**
   * Open a project's full read (the Projects view's drill-down).
   *
   * Offered on each project group header, so a conversation grouped under a
   * project can reach the whole project from where it is already being read —
   * the alternative is leaving the list and hunting for it in another tab.
   * Optional: without it the sidebar is byte-for-byte the sidebar it was.
   */
  onOpenProjectDetails?: (projectId: string) => void;
}

export function ThreadSidebar({
  threads,
  threadsLoading = false,
  activeThreadId,
  onSelectThread,
  onNewChat,
  onThreadsChanged,
  onBranchOpened,
  onExportHistory,
  onImportHistory,
  scopeLabel,
  scopeAvatar,
  ownerLabel,
  serverOnline = true,
  onOpenSettings,
  roster = false,
  bots,
  activeBot,
  projects: rosterProjects,
  activeProjectId,
  onSelectBot,
  onNewConversation,
  onPickProject,
  onOpenView,
  onOpenProjectBoard,
  threadsError = null,
  onProjectsChanged,
  onOpenProjectDetails,
}: ThreadSidebarProps) {
  const [isOpen, setIsOpen] = useState(true);
  /**
   * Whether the sidebar is currently the modal-like overlay (below `lg`).
   *
   * The same breakpoint that collapses the rail also decides whether the open
   * panel is a dialog: at `lg`+ it is an ordinary column that must not trap
   * focus, below it the backdrop covers the chat and focus must not escape
   * behind it.
   */
  const [isOverlay, setIsOverlay] = useState(false);

  // The overlay's focus management, owned by the shared a11y hooks: focus
  // moves in on open, Tab cycles inside, Escape closes, and scroll behind the
  // backdrop is locked - exactly the contract the inspector's Sheet has. The
  // trap is enabled only while the overlay is actually modal.
  const asideRef = React.useRef<HTMLElement>(null);
  const expandRef = React.useRef<HTMLButtonElement>(null);
  /**
   * Set when the reader closes the overlay, so focus can be returned to the
   * expand control. That control unmounts while the overlay is open, so the
   * trap's own restore cannot see it; this flag makes the return deliberate
   * once the collapsed rail has re-rendered.
   */
  const returnFocusRef = React.useRef(false);
  const closeOverlay = () => {
    returnFocusRef.current = true;
    setIsOpen(false);
  };
  /**
   * Select a conversation, then dismiss the drawer that was covering it.
   *
   * Below `lg` the roster is a modal overlay: leaving it open after a row is
   * chosen hides the conversation the choice opened. At `lg`+ it is an ordinary
   * column and stays. Every list (roster rows, agent/chat body, legacy hits)
   * goes through this one wrapper so no row can forget it.
   */
  const selectThread = (id: string) => {
    onSelectThread(id);
    if (isOverlay) closeOverlay();
  };
  useFocusTrap(asideRef, isOpen && isOverlay, closeOverlay);
  useScrollLock(isOpen && isOverlay);
  useEffect(() => {
    if (isOpen || !returnFocusRef.current) return;
    returnFocusRef.current = false;
    expandRef.current?.focus();
  }, [isOpen]);

  // The sidebar is a fixed 16rem rail. Below the 1024 drawer breakpoint that
  // would consume most of the viewport and leave the conversation unusable, so
  // it starts collapsed there (the roster is then an overlay sheet, and below
  // 768 the collapsed rail is the chat page's bottom navigation). The
  // breakpoint is *watched*, not sampled once: with an empty-dep effect,
  // rotating a phone or resizing the window left the rail in the state the
  // previous viewport had decided. This still runs after mount, keeping the
  // server and client first render identical.
  useEffect(() => {
    if (typeof window === "undefined" || !window.matchMedia) return;
    const query = window.matchMedia("(max-width: 1023px)");
    const apply = () => {
      setIsOverlay(query.matches);
      setIsOpen(!query.matches);
    };
    apply();
    query.addEventListener("change", apply);
    return () => query.removeEventListener("change", apply);
  }, []);
  const [search, setSearch] = useState("");
  const [serverHits, setServerHits] = useState<Array<
    Record<string, unknown>
  > | null>(null);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<{
    id: string;
    title: string;
  } | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [moving, setMoving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [importMsg, setImportMsg] = useState<string | null>(null);
  const fileRef = React.useRef<HTMLInputElement>(null);
  const [storage, setStorage] = useState<Awaited<ReturnType<typeof historyArchiveStats>> | null>(null);
  const [storageError, setStorageError] = useState<string | null>(null);
  const importMsgTimerRef = React.useRef<number | null>(null);
  useEffect(() => () => {
    if (importMsgTimerRef.current !== null) window.clearTimeout(importMsgTimerRef.current);
  }, []);
  const [messageHits, setMessageHits] = useState<SearchHit[]>([]);

  // Every search write goes through here: a query shorter than two characters
  // has no server search, so the previous hits are dropped in the event that
  // caused the change instead of an effect resetting them after a render.
  const updateSearch = (value: string) => {
    setSearch(value);
    if (value.trim().length < 2) {
      setServerHits(null);
      setMessageHits([]);
    }
  };
  // Search responses are matched against this generation before they are
  // applied, so a slow earlier query cannot paint over a newer one.
  const searchGenerationRef = React.useRef(0);
  // Collapsed/expanded state per project id. Absent = expanded, so a new
  // project's conversations are visible without a second click.
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  // The two destructive actions confirm through the shared ConfirmDialog
  // instead of blocking the page on window.confirm.
  const [deleteTarget, setDeleteTarget] = useState<{
    id: string;
    title: string;
  } | null>(null);
  const [eraseOpen, setEraseOpen] = useState(false);
  /**
   * Conversations the operator pinned.
   *
   * The pin store is shared by the roster's filter chips and the rail rows'
   * pin action, so both read one persisted list. `pinnedRef` lets a row's
   * click handler compute the next list without waiting for a re-render.
   */
  const [pinnedThreadIds, setPinnedThreadIds] = useState<string[]>(() =>
    readPinnedThreads(browserStorage()),
  );
  const pinnedRef = React.useRef(pinnedThreadIds);
  useEffect(() => {
    pinnedRef.current = pinnedThreadIds;
  }, [pinnedThreadIds]);
  const togglePin = (threadId: string) => {
    const next = togglePinnedThread(pinnedRef.current, threadId);
    pinnedRef.current = next;
    setPinnedThreadIds(next);
    if (!writePinnedThreads(browserStorage(), next)) {
      setError("Pins could not be saved in this browser.");
    }
  };

  const toggleGroup = (key: string) =>
    setCollapsed((previous) => ({ ...previous, [key]: !previous[key] }));

  const refreshStorage = useCallback(async () => {
    try {
      setStorage(await historyArchiveStats());
      setStorageError(null);
    } catch (err) {
      setStorage(null);
      setStorageError(errMsg(err));
    }
  }, []);

  // One mount read for both the project list and the archive stats. This used
  // to be two effects, each keyed on a callback that was re-created every
  // render - so both re-ran on every render and the stats read fired twice.
  useEffect(() => {
    listProjects()
      .then(setProjects)
      .catch((err) => setError(errMsg(err)));
    let live = true;
    historyArchiveStats().then(
      (stats) => {
        if (!live) return;
        setStorage(stats);
        setStorageError(null);
      },
      (err: unknown) => {
        if (!live) return;
        setStorage(null);
        setStorageError(errMsg(err));
      },
    );
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    if (search.trim().length < 2) return;
    // Each keystroke starts a new generation. A slower earlier request must
    // never overwrite the results of the query the user is actually looking at.
    const generation = searchGenerationRef.current + 1;
    searchGenerationRef.current = generation;
    const runSearch = async () => {
      const [serverResult, localResult] = await Promise.allSettled([
        searchThreads(search.trim()),
        searchLocalMessages(search),
      ]);
      if (searchGenerationRef.current !== generation) return;
      if (localResult.status === "fulfilled") setMessageHits(localResult.value);
      else
        setError(`Local message search failed. ${errMsg(localResult.reason)}`);
      if (serverResult.status === "fulfilled")
        setServerHits(serverResult.value);
      else {
        setServerHits(null);
        setError(
          `Server conversation search failed. ${errMsg(serverResult.reason)}`,
        );
      }
    };
    const t = window.setTimeout(() => {
      void runSearch().catch((err: unknown) => setError(errMsg(err)));
    }, 350);
    return () => window.clearTimeout(t);
  }, [search]);

  // A thread the Gateway has never titled has NO `title` key at all (measured:
  // all 31 rows from /threads/search), so this must go through threadTitle()
  // rather than touching t.title — the bare `.title.toLowerCase()` threw
  // "Cannot read properties of undefined (reading 'toLowerCase')" and crashed
  // the entire app on load.
  //
  // `threadTitle` takes a plain record and `Thread` is an interface (no
  // implicit index signature), so the row is widened by spreading it into a
  // fresh literal rather than bridged with `as unknown as`.
  const titleOf = (t: Thread): string => threadTitle({ ...t });
  const local = threads.filter((t) =>
    titleOf(t).toLowerCase().includes(search.toLowerCase()),
  );

  /**
   * Conversations grouped by the project the server assigned them to.
   *
   * A thread with no `projectId` is a real state — most chats are not in a
   * project — so it gets its own trailing "No project" group instead of being
   * hidden or folded into an arbitrary project. A project whose name is not in
   * the loaded list renders under its raw id rather than being dropped: an
   * unreadable project name must not cost the user their conversation.
   */
  const groups = (() => {
    const order: string[] = [];
    const buckets = new Map<string, Thread[]>();
    for (const t of local) {
      const key = t.projectId || "";
      const bucket = buckets.get(key);
      if (bucket) {
        bucket.push(t);
      } else {
        buckets.set(key, [t]);
        order.push(key);
      }
    }
    return order.map((key) => ({
      key,
      name: key
        ? projects.find((p) => p.id === key)?.name || key
        : "No project",
      isUngrouped: key === "",
      items: buckets.get(key) ?? [],
    }));
  })();

  /** One conversation row, including its options menu. */
  const renderThread = (t: Thread) => {
    const isActive = t.thread_id === activeThreadId;
    const menuOpen = menuFor === t.thread_id;
    return (
      <div
        key={t.thread_id}
        className={`group relative rounded-lg motion-safe:transition-all motion-reduce:transition-none ${isActive ? "bg-muted text-foreground elev-1" : "hover:bg-muted/50"}`}
      >
        <div className="flex items-center gap-1 pl-3 pr-1 py-1">
          <button
            type="button"
            onClick={() => selectThread(t.thread_id)}
            className={`flex items-center gap-2.5 flex-1 min-w-0 text-left text-xs py-1 ${isActive ? "font-medium text-foreground" : "text-muted-foreground group-hover:text-foreground"}`}
          >
            <MessageSquare
              className={`size-3.5 shrink-0 ${isActive ? "text-primary" : "opacity-60"}`}
            />
            {renaming?.id === t.thread_id ? (
              <input
                value={renaming.title}
                onChange={(e) =>
                  setRenaming({ id: t.thread_id, title: e.target.value })
                }
                onKeyDown={(e) => {
                  if (e.key === "Enter") void doRename();
                  if (e.key === "Escape") setRenaming(null);
                }}
                onClick={(e) => e.stopPropagation()}
                className="flex-1 min-w-0 bg-background border border-border rounded px-1.5 py-0.5 text-xs"
                aria-label="Rename conversation"
              />
            ) : (
              <span className="flex-1 min-w-0">
                <span className="block truncate">
                  {titleOf(t)}
                </span>
                {!scopeLabel && ownerLabel(t) && (
                  <span className="block text-xs text-primary/80 font-medium truncate">
                    {ownerLabel(t)}
                  </span>
                )}
              </span>
            )}
          </button>
          {renaming?.id === t.thread_id ? (
            <button
              type="button"
              onClick={() => {
                void doRename();
              }}
              className="text-xs font-semibold text-primary px-1.5"
              aria-label="Save name"
            >
              Save
            </button>
          ) : (
            <button
              type="button"
              onClick={() => setMenuFor(menuOpen ? null : t.thread_id)}
              className={`p-1.5 rounded-md text-muted-foreground hover:text-foreground hover:bg-muted ${menuOpen ? "opacity-100" : "opacity-0 group-hover:opacity-100"}`}
              aria-label={`Options for ${titleOf(t)}`}
            >
              <MoreHorizontal className="size-3.5" />
            </button>
          )}
        </div>
        {menuOpen && (
          <div className="mx-2 mb-2 rounded-xl border border-border bg-card elev-3 p-1 text-xs z-10">
            <MenuBtn
              icon={<Pencil className="size-3.5" />}
              label="Rename"
              onClick={() => {
                setRenaming({
                  id: t.thread_id,
                  title: titleOf(t),
                });
                setMenuFor(null);
              }}
            />
            <MenuBtn
              icon={<GitBranch className="size-3.5" />}
              label="Branch off (safe copy)"
              onClick={() => {
                void doBranch(t.thread_id);
              }}
            />
            {moving === t.thread_id ? (
              <div className="p-1.5 space-y-1">
                <p className="text-xs font-semibold text-muted-foreground px-1">
                  Move to project…
                </p>
                <select
                  defaultValue=""
                  onChange={(e) => {
                    void doMove(t.thread_id, e.target.value);
                  }}
                  className="w-full text-xs bg-muted/60 border border-border rounded-lg px-2 py-1.5"
                  aria-label="Move to project"
                >
                  <option value="">No project</option>
                  {projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>
              </div>
            ) : (
              <MenuBtn
                icon={<FolderInput className="size-3.5" />}
                label="Move to project…"
                onClick={() => setMoving(t.thread_id)}
              />
            )}
            <MenuBtn
              icon={<Trash2 className="size-3.5" />}
              label="Delete"
              danger
              onClick={() =>
                setDeleteTarget({
                  id: t.thread_id,
                  title: titleOf(t),
                })
              }
            />
          </div>
        )}
      </div>
    );
  };

  const doRename = async () => {
    if (!renaming?.title.trim()) return;
    const target = threads.find((t) => t.thread_id === renaming.id);
    try {
      await renameConversationTitle(renaming.id, renaming.title.trim());
    } catch (e) {
      setError(`The chat was not renamed. ${errMsg(e)}`);
      return;
    }
    try {
      if (target) {
        await upsertLocalThread({
          ...target,
          title: renaming.title.trim(),
          updated_at: new Date().toISOString(),
        });
        await refreshStorage();
      }
    } catch (err) {
      setError(errMsg(err));
    }
    setRenaming(null);
    setMenuFor(null);
    onThreadsChanged();
  };

  const doDelete = async (id: string) => {
    try {
      await deleteThread(id);
      await removeLocalThread(id);
      await refreshStorage();
    } catch (e) {
      // A failed server delete must not erase the only surviving local copy.
      setError(`The chat was not deleted. ${errMsg(e)}`);
      return;
    }
    setMenuFor(null);
    onThreadsChanged();
  };

  const doBranch = async (id: string) => {
    try {
      const b = await branchThread(id);
      setMenuFor(null);
      onThreadsChanged();
      if (b.thread_id && onBranchOpened) onBranchOpened(b.thread_id);
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const doEraseLocalHistory = async () => {
    try {
      await clearLocalStore();
      setStorage(null);
      setStorageError(null);
      onThreadsChanged();
    } catch (err) {
      setStorageError(errMsg(err));
      setError(`Local history could not be erased. ${errMsg(err)}`);
    }
  };

  const doMove = async (threadId: string, projectId: string) => {
    try {
      await moveThread(threadId, projectId || null);
      setMoving(null);
      setMenuFor(null);
      onThreadsChanged();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  // The rail's thread-row actions, kept referentially stable: this provider
  // sits above ChatShell and this sidebar re-renders on every search keystroke
  // and roster read, so an inline object would force every context consumer to
  // re-render for values that did not change.
  const threadRowActions = useMemo(
    () => ({
      onThreadsChanged,
      threadsError,
      threadsLoading,
      onRetryThreads: onThreadsChanged,
    }),
    [onThreadsChanged, threadsError, threadsLoading],
  );

  if (!isOpen) {
    // Below `md` this is the chat page's bottom navigation: the conversation
    // keeps the one column and the navigation sits at thumb height. At `md`+
    // the same markup is the narrow left rail, and the expanded roster overlays
    // from the side. Nothing is added or removed - the controls are the ones
    // the collapsed rail always had, only re-flowed on a phone.
    return (
      <nav
        aria-label="Chat navigation"
        data-collapsed-roster=""
        className="p-2 border-r border-border bg-card/40 flex flex-col items-center gap-2 max-md:fixed max-md:inset-x-0 max-md:bottom-0 max-md:z-20 max-md:h-auto max-md:flex-row max-md:justify-between max-md:border-r-0 max-md:border-t max-md:px-3 max-md:py-1.5 max-md:pb-[calc(0.375rem+env(safe-area-inset-bottom))]"
      >
        <BrandMark size={26} />
        <button
          ref={expandRef}
          type="button"
          onClick={() => setIsOpen(true)}
          className="p-2 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
          aria-label="Expand sidebar"
        >
          <PanelLeft className="size-4" />
        </button>
        <button
          type="button"
          onClick={() => onNewChat()}
          className="p-2 rounded-lg bg-primary text-primary-foreground hover:opacity-90 motion-safe:transition-opacity motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
          aria-label="New conversation"
        >
          <Plus className="size-4" />
        </button>
        {onOpenSettings && (
          <button
            type="button"
            onClick={onOpenSettings}
            className="p-2 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none mt-auto max-md:mt-0 [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
            aria-label="Open Settings"
          >
            <Settings className="size-4" />
          </button>
        )}
      </nav>
    );
  }

  return (
    <>
      {/* Below `lg` the rail is an overlay, so it needs a way out that is not
          the 16px collapse icon: tapping the covered conversation closes it.
          `aria-hidden` would hide an interactive control from AT, so it is a
          real button with a name instead. Display is decided by the same
          breakpoint the rail uses, so desktop never sees it. */}
      {isOpen && (
        <button
          type="button"
          aria-label="Close conversation sidebar"
          onClick={closeOverlay}
          className="hidden max-lg:block fixed inset-0 z-30 bg-agent-surface-canvas/80"
        />
      )}
      {/* `data-dense-controls` puts the invisible 24px hit-area floor on this
          panel's icon buttons (globals.css). Measured on the running app, 39 of
          the app's 43 undersized targets lived here — group expanders at
          16x16, the project action dots at 20x20 — and they are the most
          frequently clicked controls in the product. */}
      <aside
        ref={asideRef}
        data-dense-controls=""
        /* Below `lg` the overlay is announced as a dialog named by its title:
           the backdrop covers the chat and the shared focus trap owns Tab and
           Escape. `aria-modal` is deliberately NOT claimed - the page behind
           the backdrop is not made inert for assistive technology, so the
           attribute would promise modality the markup does not implement; the
           trap is what actually holds focus. At `lg`+ the very same element is
           a plain column and claims no dialog role. */
        role={isOverlay ? "dialog" : undefined}
        aria-labelledby={isOverlay ? "thread-sidebar-title" : undefined}
        className="flex h-full w-64 shrink-0 flex-col border-r border-border/80 bg-agent-surface-panel motion-safe:transition-all motion-reduce:transition-none max-lg:absolute max-lg:inset-y-0 max-lg:left-0 max-lg:z-40 max-lg:elev-3"
      >
        {/* Top Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-border/70 px-4 py-3">
          <div className="flex items-center gap-2 min-w-0">
            <span id="thread-sidebar-title" className="text-xs font-semibold text-foreground truncate">
              {scopeLabel ? `${scopeLabel}'s Space` : "Agent Workspace"}
            </span>
          </div>
          <button
            type="button"
            onClick={closeOverlay}
            className="p-1.5 rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted motion-safe:transition-colors motion-reduce:transition-none shrink-0 [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
            aria-label="Collapse sidebar"
          >
            <PanelLeftClose className="size-4" />
          </button>
        </div>

        {/* The sidebar's ONE scroll region. The conversation lists and the
            history footer travel together under a single scrollbar, so an
            expanded list longer than the viewport is reachable by scrolling
            instead of overflowing a container that could not scroll. */}
        <div className="flex-1 min-h-0 overflow-y-auto">
          {roster ? (
            <ChatRoster
              threads={threads}
              search={search}
              onSearchChange={updateSearch}
              activeThreadId={activeThreadId}
              onSelectThread={selectThread}
              serverHits={serverHits}
              messageHits={messageHits}
              searchError={error}
              threadsError={threadsError}
              onRetryThreads={() => onThreadsChanged()}
              threadsLoading={threadsLoading}
              pinnedThreadIds={pinnedThreadIds}
            >
              {(visibleThreads) => (
                <ThreadRowActionsContext.Provider
                  value={threadRowActions}
                >
                  <ChatShell
                    bots={bots}
                    activeBot={activeBot}
                    threads={visibleThreads}
                    projects={rosterProjects}
                    activeThreadId={activeThreadId}
                    activeProjectId={activeProjectId}
                    onSelectBot={onSelectBot}
                    onSelectThread={selectThread}
                    onNewConversation={onNewConversation}
                    onPickProject={onPickProject}
                    onOpenView={onOpenView}
                    onProjectsChanged={onProjectsChanged}
                    pinnedThreadIds={pinnedThreadIds}
                    onTogglePin={togglePin}
                    {...(onOpenProjectDetails ? { onOpenProjectDetails } : {})}
                    {...(onOpenProjectBoard ? { onOpenProjectBoard } : {})}
                  />
                </ThreadRowActionsContext.Provider>
              )}
            </ChatRoster>
          ) : (
            <>
              {/* Legacy fallback when rail is not supplied */}
              <div className="p-3 pb-2 space-y-2">
                <button
                  type="button"
                  onClick={() => onNewChat()}
                  className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl bg-primary text-primary-foreground text-xs font-semibold hover:opacity-95 shadow-xs motion-safe:transition-opacity motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11"
                  title={
                    scopeLabel
                      ? `Start a new chat with ${scopeLabel}`
                      : "Start a new chat"
                  }
                >
                  <Plus className="size-4" />
                  <span className="truncate">
                    {scopeLabel ? `New chat with ${scopeLabel}` : "New Chat"}
                  </span>
                </button>
                <div
                  className="flex items-center gap-2 px-1"
                  title={
                    scopeLabel
                      ? `Showing only ${scopeLabel}'s conversations — switch bots above to see others`
                      : "Showing every conversation across all bots"
                  }
                >
                  {scopeLabel ? (
                    <>
                      <span className="size-5 rounded-md bg-primary/10 text-primary flex items-center justify-center text-xs font-bold overflow-hidden shrink-0">
                        {scopeAvatar || scopeLabel.slice(0, 2).toUpperCase()}
                      </span>
                      <span className="text-xs font-semibold truncate flex-1">
                        {scopeLabel}'s space
                      </span>
                    </>
                  ) : (
                    <span className="text-xs font-semibold text-muted-foreground">
                      All conversations
                    </span>
                  )}
                  <span className="text-xs px-1.5 py-0.5 rounded-full bg-muted text-muted-foreground font-bold">
                    {threadsLoading ? "…" : threads.length}
                  </span>
                </div>
              </div>

              <div className="px-3 py-1">
                <div className="relative flex items-center">
                  <Search className="size-3.5 absolute left-2.5 text-muted-foreground" />
                  <input
                    type="text"
                    value={search}
                    onChange={(e) => updateSearch(e.target.value)}
                    placeholder="Search conversations…"
                    aria-label="Search conversations"
                    className="w-full bg-muted/50 border border-border/60 rounded-lg pl-8 pr-2.5 py-1.5 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary/40"
                  />
                </div>
                {error && (
                  <p className="text-xs text-destructive mt-1.5">{error}</p>
                )}
              </div>

              <div className="p-2 space-y-1">
                {serverHits !== null && (
                  <p className="px-2 pt-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                    Server results ({serverHits.length})
                  </p>
                )}
                {threadsLoading && serverHits === null ? (
                  <div className="text-center py-8 text-xs text-muted-foreground">
                    Loading conversations…
                  </div>
                ) : (serverHits !== null ? [] : local).length === 0 &&
                  serverHits === null ? (
                  <div className="text-center py-8 text-xs text-muted-foreground">
                    {threadsError ? (
                      <div role="alert" className="space-y-1.5 text-destructive">
                        <p>Conversations could not be read. {threadsError}</p>
                        <button
                          type="button"
                          onClick={() => onThreadsChanged()}
                          className="min-h-6 rounded-md border border-current px-2 py-0.5 text-[11px] font-semibold hover:bg-destructive/10"
                        >
                          Retry
                        </button>
                      </div>
                    ) : search.trim() ? (
                      "No conversations found"
                    ) : (
                      "No conversations yet — send a message to start one."
                    )}
                  </div>
                ) : (
                  serverHits !== null
                      ? serverHits.slice(0, 15).map((h, i) => {
                          const id =
                            text(h["thread_id"]) || text(h["id"]) || String(i);
                          const title =
                            text(h["title"]) ||
                            text(h["display_name"]) ||
                            "Untitled";
                          return (
                            <button
                              key={id}
                              type="button"
                              data-hit-row=""
                              onClick={() => selectThread(id)}
                              className="w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-left text-xs text-muted-foreground hover:bg-muted/50 hover:text-foreground motion-safe:transition-all motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11"
                            >
                              <MessageSquare className="size-3.5 shrink-0 opacity-60" />
                              <span className="truncate flex-1">{title}</span>
                            </button>
                          );
                        })
                      : groups.map((group) => {
                          const isCollapsed = collapsed[group.key] === true;
                          return (
                            <div key={group.key} className="space-y-0.5">
                              {/* Two controls, so they sit in one row rather than
                                  one inside the other: the expander owns the whole
                                  line, and the drill-down is a separate 26px
                                  target beside it (above the 24px floor, so it
                                  needs no grown hit area on a 2px stack). */}
                              <div className="flex items-center gap-1">
                              <button
                                type="button"
                                data-hit-row=""
                                onClick={() => toggleGroup(group.key)}
                                aria-expanded={!isCollapsed}
                                className="w-full flex items-center gap-1.5 px-2 pt-1.5 pb-0.5 text-left flex-1 min-w-0 text-xs font-semibold uppercase tracking-wide text-muted-foreground hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11"
                                title={
                                  group.isUngrouped
                                    ? "Conversations not in any project"
                                    : `Conversations in ${group.name}`
                                }
                              >
                                {isCollapsed ? (
                                  <ChevronRight className="size-3 shrink-0" />
                                ) : (
                                  <ChevronDown className="size-3 shrink-0" />
                                )}
                                {group.isUngrouped ? (
                                  <MessageSquare className="size-3 shrink-0" />
                                ) : (
                                  <Folder className="size-3 shrink-0" />
                                )}
                                <span className="truncate flex-1 normal-case tracking-normal">
                                  {group.name}
                                </span>
                                <span className="font-bold">
                                  {group.items.length}
                                </span>
                              </button>
                              {!group.isUngrouped && onOpenProjectDetails && (
                                <button
                                  type="button"
                                  onClick={() => onOpenProjectDetails(group.key)}
                                  className="p-1.5 rounded-md text-muted-foreground hover:text-primary hover:bg-muted shrink-0 motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
                                  aria-label={`Open full project details for ${group.name}`}
                                >
                                  <FolderSearch className="size-3.5" />
                                </button>
                              )}
                              </div>
                              {!isCollapsed && (
                                <div className="space-y-1">
                                  <VirtualThreadRows
                                    rows={group.items}
                                    renderRow={renderThread}
                                  />
                                </div>
                              )}
                            </div>
                          );
                        })
                )}
                {messageHits.length > 0 && (
                  <>
                    <p className="px-2 pt-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                      In messages ({messageHits.length})
                    </p>
                    {messageHits.map((h) => (
                      <button
                        key={`${h.thread_id}-${h.messageId}`}
                        type="button"
                        onClick={() => selectThread(h.thread_id)}
                        className="w-full flex items-start gap-2.5 px-3 py-2 rounded-lg text-left motion-safe:transition-all motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 text-muted-foreground hover:bg-muted/50 hover:text-foreground"
                      >
                        <FileText className="size-3.5 shrink-0 opacity-60 mt-0.5" />
                        <span className="flex-1 min-w-0">
                          <span className="block truncate text-xs font-medium">
                            {h.title}
                          </span>
                          <span className="block truncate text-xs opacity-80">
                            {h.snippet}
                          </span>
                        </span>
                      </button>
                    ))}
                  </>
                )}
              </div>
            </>
          )}

          {/* History storage footer. Marked as a keep-out region: the lion companion's
            hit area is `pointer-events: auto`, and a live hit-test found it sitting
            on top of both Backup and Restore — the two controls that move the user's
            whole conversation archive in or out. */}
          <div
            data-lion-pet-keepout=""
            className="p-3 border-t border-border/60 space-y-2"
          >
            <p
              className={`text-xs ${storageError ? "text-destructive" : "text-muted-foreground"}`}
              title={
                storageError
                  ? `Local history storage error: ${storageError}`
                  : serverOnline
                    ? "Counts are local to this browser; server history is available"
                    : "No server connection — this browser keeps a bounded local copy until the Gateway is reachable"
              }
            >
              💾{" "}
              {storage
                ? `${storage.threads} local chats • ${storage.messages} local msgs${storage.evicted + storage.expired > 0 ? ` • ${storage.evicted} evicted, ${storage.expired} expired` : ""}`
                : storageError
                  ? "local history unavailable"
                  : "loading local history…"}{" "}
              •{" "}
              {storageError
                ? "storage error"
                : serverOnline
                  ? "server history available"
                  : "local only"}
            </p>
            {importMsg && (
              <p className="text-xs text-agent-status-online">{importMsg}</p>
            )}
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => void onExportHistory()}
                className="flex-1 inline-flex items-center justify-center gap-1 px-2 py-1.5 rounded-lg border border-border text-xs font-medium hover:bg-muted"
                title="Download the complete local history as a file"
              >
                <Download className="size-3.5" /> Backup
              </button>
              <button
                type="button"
                onClick={() => fileRef.current?.click()}
                className="flex-1 inline-flex items-center justify-center gap-1 px-2 py-1.5 rounded-lg border border-border text-xs font-medium hover:bg-muted"
                title="Restore history from a backup file"
              >
                <Upload className="size-3.5" /> Restore
              </button>
              <input
                ref={fileRef}
                type="file"
                accept="application/json,.json"
                className="hidden"
                onChange={(e) => {
                  void (async () => {
                    const f = e.target.files?.[0];
                    e.target.value = "";
                    if (!f) return;
                    try {
                      setImportMsg(await onImportHistory(f));
                    } catch (err) {
                      setError(
                        err instanceof Error ? err.message : "Import failed.",
                      );
                    }
                    if (importMsgTimerRef.current !== null) window.clearTimeout(importMsgTimerRef.current);
                    importMsgTimerRef.current = window.setTimeout(() => {
                      importMsgTimerRef.current = null;
                      setImportMsg(null);
                    }, 5000);
                  })();
                }}
              />
            </div>
            <div className="flex flex-col gap-1.5 text-xs text-muted-foreground">
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span>{branding.name}</span>
                  {onOpenSettings && (
                    /* `min-h-6` below: measured 56x19. */
                    <button
                      type="button"
                      onClick={onOpenSettings}
                      className="inline-flex items-center justify-center gap-1 min-h-6 text-muted-foreground hover:text-foreground p-0.5 rounded hover:bg-muted"
                      title="Open Settings"
                    >
                      <Settings className="size-3" />
                      <span className="text-xs">Settings</span>
                    </button>
                  )}
                </div>
                <span className="text-xs px-1.5 py-0.5 rounded bg-muted/80">
                  v{packageJson.version}
                </span>
              </div>
              <button
                type="button"
                onClick={() => setEraseOpen(true)}
                className="inline-flex min-h-7 w-full items-center justify-between gap-2 rounded-lg px-1.5 text-left font-semibold text-destructive/80 hover:bg-destructive/5 hover:text-destructive"
                title="Erases only the archive saved in this browser on this computer. Server copies are kept."
                aria-label="Erase local history on this computer only"
              >
                <span className="whitespace-nowrap">Erase local history</span>
                <span className="whitespace-nowrap text-[11px] font-normal text-muted-foreground">
                  this computer only
                </span>
              </button>
            </div>
          </div>
        </div>
      </aside>

      {deleteTarget !== null && (
        <ConfirmDialog
          open
          onCancel={() => setDeleteTarget(null)}
          onConfirm={async () => {
            const target = deleteTarget;
            setDeleteTarget(null);
            await doDelete(target.id);
          }}
          title="Delete conversation?"
          description={`Delete "${deleteTarget.title}"? This removes its history.`}
          confirmLabel="Delete"
          destructive
        />
      )}

      {eraseOpen && (
        <ConfirmDialog
          open
          onCancel={() => setEraseOpen(false)}
          onConfirm={async () => {
            setEraseOpen(false);
            await doEraseLocalHistory();
          }}
          title="Erase this computer's local history copy?"
          description={
            serverOnline
              ? "This removes the chat archive saved in this browser on this computer only. It does not delete anything from the server - server copies of your conversations are kept."
              : "This removes the chat archive saved in this browser on this computer only. The server is unreachable right now, so no server copy can be checked or restored from here."
          }
          confirmLabel="Erase local copy"
          destructive
        />
      )}
    </>
  );
}

function MenuBtn(props: {
  icon: React.ReactNode;
  label: string;
  onClick: () => void;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-left motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 ${props.danger ? "text-destructive hover:bg-destructive/10" : "text-foreground/80 hover:bg-muted"}`}
    >
      {props.icon}
      <span>{props.label}</span>
    </button>
  );
}

/** One thread row's height before it is measured. */
const THREAD_ROW_ESTIMATE = 40;
/** Rows kept mounted above and below the viewport while scrolling. */
const THREAD_OVERSCAN = 5;

/**
 * The nearest scrollable ancestor of `ref`.
 *
 * `undefined` until the first layout pass resolves it, then the element, or
 * `null` when there is none. The sidebar's single scroller is an ancestor of
 * every group list, so it is found rather than created: a nested scroller
 * would steal the wheel from the sidebar and overflow its fixed rail.
 */
function useScrollParent(
  ref: RefObject<HTMLElement | null>,
): HTMLElement | null | undefined {
  const [element, setElement] = useState<HTMLElement | null | undefined>(
    undefined,
  );
  useLayoutEffect(() => {
    let node = ref.current?.parentElement ?? null;
    while (node) {
      const overflowY = window.getComputedStyle(node).overflowY;
      if (
        overflowY === "auto" ||
        overflowY === "scroll" ||
        overflowY === "overlay"
      ) {
        setElement(node);
        return;
      }
      node = node.parentElement;
    }
    setElement(null);
  }, [ref]);
  return element;
}

/**
 * One project group's thread rows, virtualized against the sidebar scroller.
 *
 * The list sits partway down the sidebar, so `scrollMargin` is its offset from
 * the scroller's top, re-read after every render (groups above collapse and
 * expand). Rows are measured: a thread with an owner badge or an open options
 * menu is taller than one line.
 */
function VirtualThreadRows({
  rows,
  renderRow,
}: {
  rows: Thread[];
  renderRow: (thread: Thread) => ReactNode;
}) {
  const listRef = React.useRef<HTMLDivElement>(null);
  const scrollElement = useScrollParent(listRef);
  const [scrollMargin, setScrollMargin] = useState(0);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollElement ?? null,
    estimateSize: () => THREAD_ROW_ESTIMATE,
    overscan: THREAD_OVERSCAN,
    scrollMargin,
    getItemKey: (index) => rows[index]?.thread_id ?? String(index),
  });

  // Measured after layout, not derived: the offset above this list changes
  // whenever the parent re-renders (a group above collapses or expands), and
  // `renderRow` is recreated by the parent on every one of those renders, so
  // its identity is the signal to re-measure. The threshold keeps the state
  // write from looping on the margin it just set.
  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list || !scrollElement) return;
    const margin =
      list.getBoundingClientRect().top -
      scrollElement.getBoundingClientRect().top +
      scrollElement.scrollTop;
    setScrollMargin((previous) =>
      Math.abs(previous - margin) < 0.5 ? previous : margin,
    );
  }, [scrollElement, renderRow]);

  // Not resolved yet: one layout pass, nothing painted.
  if (scrollElement === undefined) return null;
  // No scroller around this list: render every row rather than hiding them
  // behind a virtualizer that has no viewport to measure against.
  if (scrollElement === null) {
    return <div ref={listRef}>{rows.map(renderRow)}</div>;
  }
  return (
    <div
      ref={listRef}
      data-thread-rows=""
      style={{
        height: `${virtualizer.getTotalSize() - scrollMargin}px`,
        position: "relative",
        width: "100%",
      }}
    >
      {virtualizer.getVirtualItems().map((virtualRow) => {
        const thread = rows[virtualRow.index];
        if (!thread) return null;
        return (
          <div
            key={virtualRow.key}
            data-index={virtualRow.index}
            ref={virtualizer.measureElement}
            className="pb-1"
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              transform: `translateY(${virtualRow.start - scrollMargin}px)`,
            }}
          >
            {renderRow(thread)}
          </div>
        );
      })}
    </div>
  );
}
