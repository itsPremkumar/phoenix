"use client";

import React, { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  Activity,
  ExternalLink,
  FileText,
  Gavel,
  ListChecks,
  MessagesSquare,
  RefreshCw,
  Settings2,
  ShieldCheck,
  X,
  Plus,
  FolderPlus,
  Folder,
  ChevronDown,
  Clock,
  Code2,
  Bot,
} from "lucide-react";
import {
  projectThreads,
  type Project,
  type ProjectThread,
} from "@/lib/projects";
import {
  projectQuickActions,
  projectStatusText,
  projectConversationRows,
  conversationListClaim,
  type QuickAction,
  type ProjectConversationRow,
  UNAVAILABLE_SOURCES,
} from "@/lib/chat-shell";
import { ProjectOverviewPanel } from "@/components/sections/ProjectOverviewPanel";
import { ProjectCrewPanel } from "@/components/sections/ProjectCrewPanel";
import { WorkspaceView } from "@/lib/workspace-view";
import { get } from "@/lib/http";
import { Badge, Btn, SkeletonList } from "@/components/ui";
import { nextInspectorTabIndex } from "@/components/chat/ChatInspector";
import {
  CountTile,
  Failed,
  Loading,
  ServerSaidNothing,
  SourceUnavailable,
} from "./Honest";
import type { BotProfile } from "@/types/bots";
import { botDisplayName } from "@/types/bots";
import { DEFAULT_AGENT_NAME } from "@/lib/default-agent";

/** One conversations read, kept with the project that started it. */
interface ThreadsRead {
  projectId: string;
  loading: boolean;
  threads: ProjectThread[] | null;
  error: string | null;
}

export interface ProjectDetailPanelProps {
  project: Project | null;
  activeBot?: BotProfile | null;
  projects?: Project[];
  onOpenView: (view: WorkspaceView) => void;
  onOpenThread: (threadId: string) => void;
  onNewConversationInProject: () => void;
  onClose?: () => void;
  onPickProject?: (projectId: string | null) => void;
  onNewProject?: () => void;
  /**
   * Open this project's *full* read — the Projects view's drill-down.
   *
   * This panel is the summary *beside* the transcript (name, agent, status and
   * the conversations it has had). It is deliberately not a second copy of the
   * inspector: the header offers a way out to the whole project rather than
   * pretending five tabs are seventeen reads. Without a handler the control is
   * not offered, so a surface that has no route cannot advertise one.
   */
  onOpenProjectDetails?: (projectId: string) => void;
}

export function ProjectDetailPanel(props: ProjectDetailPanelProps) {
  const {
    project,
    activeBot,
    projects = [],
    onOpenView,
    onOpenThread,
    onNewConversationInProject,
    onClose,
    onPickProject,
    onNewProject,
    onOpenProjectDetails,
  } = props;

  const [tab, setTab] = useState<"overview" | "conversations" | "files" | "tasks" | "settings">("overview");
  // The tab row and its panel need ids that stay unique when the inspector
  // column and the legacy shell both mount this panel.
  const tabIdBase = useId();
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const projectId = project?.id ?? null;
  // One conversations read, kept with the project that started it. A bare row
  // list cannot say whose rows it holds, so a project switch used to keep the
  // previous project's conversations (Overview strip, Conversations tab and
  // badge) until the new read resolved - and a slow old response could land
  // last and overwrite the newer project's rows.
  const [threadsRead, setThreadsRead] = useState<ThreadsRead | null>(null);
  const threadsSeq = useRef(0);
  const [quickResult, setQuickResult] = useState<{ route: string; ok: boolean; text: string } | null>(null);
  const [quickBusy, setQuickBusy] = useState<string | null>(null);

  const loadThreads = useCallback(async () => {
    const token = ++threadsSeq.current;
    if (!projectId) {
      setThreadsRead(null);
      return;
    }
    // A refresh keeps this project's rows readable; a read for a different
    // project starts from nothing so its rows can never be shown under the
    // wrong header. The token, not the id alone, also covers two reads of the
    // same project landing out of order.
    setThreadsRead((previous) =>
      previous?.projectId === projectId
        ? { ...previous, loading: true, error: null }
        : { projectId, loading: true, threads: null, error: null },
    );
    try {
      const threads = await projectThreads(projectId);
      if (threadsSeq.current === token) {
        setThreadsRead({ projectId, loading: false, threads, error: null });
      }
    } catch (error) {
      if (threadsSeq.current === token) {
        setThreadsRead({
          projectId,
          loading: false,
          threads: null,
          error: error instanceof Error ? error.message : String(error),
        });
      }
    }
  }, [projectId]);

  useEffect(() => {
    void loadThreads();
  }, [loadThreads]);

  // Only the read for the project on screen is visible, so switching projects
  // shows the loading claim immediately rather than the previous rows.
  const threadsForProject = threadsRead?.projectId === projectId ? threadsRead : null;
  const threads = threadsForProject?.threads ?? null;
  const threadsError = threadsForProject?.error ?? null;
  const loadingThreads = Boolean(projectId) && (threadsForProject?.loading ?? true);

  useEffect(() => {
    setQuickResult(null);
  }, [projectId]);

  const rows: ProjectConversationRow[] = threads ? projectConversationRows(threads) : [];
  // One decision for both lists in this panel. The conversation read can be
  // in flight, failed, empty or populated, and each is a different claim; the
  // Overview strip used to check emptiness before checking the error, so a
  // failed read rendered as "No conversations in this project yet."
  const conversationClaim = conversationListClaim({
    loading: loadingThreads && threads === null,
    error: threadsError,
    count: rows.length,
  });
  const phase: string | null = null;

  const runQuickAction = async (action: QuickAction) => {
    if (!action.enabled) return;
    setQuickBusy(action.id);
    setQuickResult(null);
    try {
      const body = action.method === "GET" ? await get<unknown>(pathOf(action)) : null;
      setQuickResult({ route: action.route, ok: true, text: render(body) });
    } catch (error) {
      setQuickResult({
        route: action.route,
        ok: false,
        text: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setQuickBusy(null);
    }
  };

  const tabs: Array<[typeof tab, string, React.ReactNode, string | number | null]> = [
    ["overview", "Overview", <ShieldCheck className="size-3.5" key="i" />, null],
    ["conversations", "Conversations", <MessagesSquare className="size-3.5" key="i" />, rows.length],
    ["files", "Files", <FileText className="size-3.5" key="i" />, null],
    ["tasks", "Tasks", <ListChecks className="size-3.5" key="i" />, null],
    ["settings", "Settings", <Settings2 className="size-3.5" key="i" />, null],
  ];

  if (!project) {
    return (
      <div className="flex flex-col h-full bg-card/60 border-l border-border/60 select-none overflow-y-auto p-4 space-y-4" data-shell="project-detail">
        <div className="flex items-center justify-between pb-3 border-b border-border/50">
          <div className="flex items-center gap-2">
            <Folder className="size-4 text-primary" />
            <span className="font-semibold text-xs text-foreground">Project Inspector</span>
          </div>
          {onClose && (
            /* An icon-only button has no text content, so without an explicit
             * label this is announced as just "button" — the audit found
             * exactly one control in this panel with no accessible name. The
             * glyph is `aria-hidden` so it is not announced twice. */
            <button
              type="button"
              onClick={onClose}
              aria-label="Close Inspector"
              title="Close Inspector"
              className="p-1 rounded text-muted-foreground hover:text-foreground transition-colors"
            >
              <X className="size-4" aria-hidden="true" />
            </button>
          )}
        </div>
        <div className="text-center py-8 space-y-3">
          <div className="size-12 rounded-xl bg-muted/60 text-muted-foreground mx-auto flex items-center justify-center">
            <Folder className="size-6" />
          </div>
          <div className="space-y-1">
            {/* h3, not h4: this empty state is a child of the section's h2, and
                an h4 skipped a level. Measured by the UI audit's DOM check
                (`heading_skips`), which reports `h2 -> h4` on every view that
                mounts this panel. The classes are unchanged, so the visual
                density is identical and only the accessibility tree moves. */}
            <h3 className="text-xs font-semibold text-foreground">No Project Selected</h3>
            <p className="text-[11px] text-muted-foreground max-w-xs mx-auto">
              Select or create a project to inspect files, team tasks, and conversations.
            </p>
          </div>
          {projects.length > 0 && (
            <div className="pt-2 text-left space-y-1.5">
              <span className="text-[11px] font-semibold text-muted-foreground uppercase tracking-wider">Select Project</span>
              <div className="space-y-1 max-h-48 overflow-y-auto">
                {projects.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => onPickProject?.(p.id)}
                    className="w-full text-left px-2.5 py-1.5 rounded-lg border border-border/60 hover:border-primary/40 hover:bg-muted/40 text-xs flex items-center gap-2 transition-colors"
                  >
                    <Folder className="size-3.5 text-primary shrink-0" />
                    <span className="truncate flex-1 font-medium">{p.name || p.id}</span>
                  </button>
                ))}
              </div>
            </div>
          )}
          {onNewProject && (
            <Btn variant="ghost" onClick={onNewProject} className="w-full gap-1.5 text-xs mt-2">
              <FolderPlus className="size-3.5" /> Create New Project
            </Btn>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-full bg-card/60 border-l border-border/60 select-none overflow-y-auto" data-shell="project-detail">
      {/* ── 1. Inspector Header ───────────────────────────────────────── */}
      <div className="p-3.5 border-b border-border/50 flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <div className="size-7 rounded-lg bg-primary/10 text-primary flex items-center justify-center shrink-0">
            <Folder className="size-4" />
          </div>
          <span className="font-semibold text-xs text-foreground truncate">
            Project: {project.name || project.id}
          </span>
        </div>

        {onOpenProjectDetails && (
          /* The way out of the summary and into the whole project: the staff
             list, the crew, the seventeen live reads. Sits in the header
             because that is the one row that is visible on every tab of this
             panel — a control buried in Overview would only be reachable from
             the tab already showing what it leads to. */
          <button
            type="button"
            onClick={() => onOpenProjectDetails(project.id)}
            className="ml-auto inline-flex items-center gap-1 shrink-0 px-2 py-1 rounded-lg text-[11px] font-semibold text-primary hover:bg-muted/60 transition-colors cursor-pointer"
            title="Open this project's full read: staff, crew, runs, memory and health"
          >
            <ExternalLink className="size-3" aria-hidden="true" />
            Full details
          </button>
        )}

        {onClose && (
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted/60 transition-colors"
            title="Close Inspector"
            aria-label="Close Inspector"
          >
            <X className="size-4" />
          </button>
        )}
      </div>

      {/* ── 2. Segmented Pill Tabs ───────────────────────────────────── */}
      <div className="p-2 border-b border-border/50 shrink-0">
        <div className="flex items-center gap-1 overflow-x-auto pb-0.5" role="tablist" aria-label="Project inspector">
          {tabs.map(([id, label, icon, count], index) => {
            const isSelected = tab === id;
            return (
              <button
                key={id}
                ref={(node) => {
                  tabRefs.current[index] = node;
                }}
                type="button"
                role="tab"
                id={`${tabIdBase}-tab-${id}`}
                aria-selected={isSelected}
                /* Only the rendered panel exists, so only the selected tab may
                   claim to control one; a dangling aria-controls is worse than
                   none because AT follows it into nothing. */
                aria-controls={isSelected ? `${tabIdBase}-panel` : undefined}
                tabIndex={isSelected ? 0 : -1}
                onClick={() => setTab(id)}
                onKeyDown={(event) => {
                  // Roving focus: arrows, Home and End move both the selection
                  // and the focus. The reducer is the chat inspector's own, so
                  // the two tab rows in this app cannot drift apart.
                  const next = nextInspectorTabIndex(index, event.key, tabs.length);
                  if (next === null) return;
                  event.preventDefault();
                  const target = tabs[next];
                  if (!target) return;
                  setTab(target[0]);
                  tabRefs.current[next]?.focus();
                }}
                className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl text-xs font-medium transition-all shrink-0 cursor-pointer ${
                  isSelected
                    ? "bg-primary text-primary-foreground font-semibold shadow-xs"
                    : "text-muted-foreground hover:bg-muted hover:text-foreground"
                }`}
              >
                {icon}
                <span>{label}</span>
                {count !== null && (
                  <span
                    className={`text-[11px] px-1.5 py-0.2 rounded-full tabular-nums ${
                      isSelected ? "bg-white/20 text-white" : "bg-muted text-muted-foreground"
                    }`}
                  >
                    {count}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>

      {/* ── 3. Tab Contents ──────────────────────────────────────────── */}
      <div
        id={`${tabIdBase}-panel`}
        role="tabpanel"
        aria-labelledby={`${tabIdBase}-tab-${tab}`}
        className="p-3 space-y-4 flex-1 overflow-y-auto"
      >
        {/* OVERVIEW TAB (Mirrors the Reference Design) */}
        {tab === "overview" && (
          <div className="space-y-4">
            {/* Project Details Card */}
            <div className="space-y-2">
              <p className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Project Details
              </p>
              <div className="rounded-xl border border-border/70 bg-card p-3 space-y-2 text-xs">
                <div className="flex items-center justify-between">
                  <span className="text-muted-foreground">Name</span>
                  <span className="font-semibold text-foreground truncate max-w-44">
                    {project.name || "Untitled"}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-muted-foreground">Agent</span>
                  <div className="flex items-center gap-1.5 font-medium text-foreground">
                    <div className="size-5 rounded-md bg-primary/10 text-primary flex items-center justify-center text-[11px]">
                      {activeBot?.avatar || <Code2 className="size-3" />}
                    </div>
                    <span>{activeBot ? botDisplayName(activeBot) : DEFAULT_AGENT_NAME}</span>
                  </div>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-muted-foreground">Created</span>
                  <span className="text-foreground">
                    {project.created_at
                      ? new Date(project.created_at).toLocaleDateString(undefined, {
                          month: "short",
                          day: "numeric",
                          year: "numeric",
                        })
                      : "not reported"}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-muted-foreground">Status</span>
                  {/*
                    The word, never a colour. `projectStatusText`'s contract is
                    explicit: `toProject` substitutes the server's own default
                    when the field is absent, so this cannot tell "the server
                    said active" from "the server said nothing and the client
                    filled it in" — and a green dot asserts a liveness verdict
                    the read did not support. A fabricated date sat in the row
                    above for the same reason and is gone.
                  */}
                  <span className="text-[11px] font-medium text-muted-foreground">
                    {projectStatusText(project.status)}
                  </span>
                </div>
              </div>
            </div>

            {/* Recent Conversations */}
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                  Recent Conversations
                </p>
                <button
                  type="button"
                  onClick={() => setTab("conversations")}
                  className="text-[11px] text-primary hover:underline font-medium"
                >
                  View all →
                </button>
              </div>

              {conversationClaim === "error" ? (
                <Failed
                  what="Recent conversations"
                  reason={threadsError || "The read failed without a reason."}
                  onRetry={() => void loadThreads()}
                />
              ) : conversationClaim === "loading" ? (
                <SkeletonList rows={2} />
              ) : conversationClaim === "empty" ? (
                <div className="rounded-xl border border-dashed border-border/70 p-3 text-center text-xs text-muted-foreground">
                  No conversations in this project yet.
                </div>
              ) : (
                <div className="space-y-1">
                  {rows.slice(0, 3).map((row) => (
                    <button
                      key={row.threadId}
                      type="button"
                      onClick={() => onOpenThread(row.threadId)}
                      className="w-full flex items-center justify-between gap-2 p-2 rounded-xl border border-border/60 bg-card hover:border-primary/40 text-left transition-colors cursor-pointer group"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <MessagesSquare className="size-3.5 text-muted-foreground group-hover:text-primary transition-colors shrink-0" />
                        <span className="text-xs font-medium text-foreground truncate">
                          {row.displayName || "Conversation"}
                        </span>
                      </div>
                      <span className="text-[11px] text-muted-foreground shrink-0">
                        {row.relative || row.whenText}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Quick Actions */}
            <div className="space-y-2">
              <p className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Quick Actions
              </p>
              <div className="space-y-1.5">
                <button
                  type="button"
                  onClick={onNewConversationInProject}
                  className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl bg-primary text-primary-foreground font-semibold text-xs shadow-xs hover:opacity-95 transition-opacity cursor-pointer"
                >
                  <Plus className="size-3.5" />
                  <span>New Conversation</span>
                </button>

                <button
                  type="button"
                  onClick={() => onOpenView("files")}
                  className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl border border-border/70 bg-card hover:bg-muted text-foreground text-xs font-medium transition-colors cursor-pointer"
                >
                  {/* FilesSection reads one conversation's workspace and there is
                      no project-scoped upload entry point, so this says what it
                      does - opens the Files view - rather than promising an
                      upload it cannot perform. */}
                  <FileText className="size-3.5 text-muted-foreground" />
                  <span>Open Files</span>
                </button>

                {onNewProject && (
                  <button
                    type="button"
                    onClick={onNewProject}
                    className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl border border-border/70 bg-card hover:bg-muted text-foreground text-xs font-medium transition-colors cursor-pointer"
                  >
                    <FolderPlus className="size-3.5 text-muted-foreground" />
                    <span>Create New Project</span>
                  </button>
                )}
              </div>
            </div>

            {/* Switch Project */}
            {projects.length > 0 && onPickProject && (
              <div className="space-y-2 pt-1 border-t border-border/50">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                  Switch Project
                </p>
                <div className="relative">
                  <select
                    value={project.id}
                    onChange={(e) => onPickProject(e.target.value || null)}
                    className="w-full text-xs bg-card border border-border/80 rounded-xl px-3 py-2 text-foreground focus:outline-none focus:ring-1 focus:ring-primary/40 font-medium cursor-pointer appearance-none"
                    aria-label="Switch project"
                  >
                    {projects.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name || p.id}
                      </option>
                    ))}
                    <option value="">None (Standalone)</option>
                  </select>
                  <ChevronDown className="size-3.5 text-muted-foreground absolute right-3 top-1/2 -translate-y-1/2 pointer-events-none" />
                </div>
              </div>
            )}
          </div>
        )}

        {/* CONVERSATIONS TAB */}
        {tab === "conversations" && (
          <div className="space-y-2">
            <div className="flex items-center justify-between pb-1">
              <span className="text-xs font-semibold text-foreground flex items-center gap-1.5">
                <MessagesSquare className="size-3.5 text-primary" />
                <span>Conversations ({rows.length})</span>
              </span>
              <button
                type="button"
                onClick={() => void loadThreads()}
                disabled={loadingThreads}
                className="p-1 rounded-md text-muted-foreground hover:text-foreground hover:bg-muted text-xs"
                aria-label="Refresh conversations"
                title="Refresh conversations"
              >
                <RefreshCw className={`size-3 ${loadingThreads ? "animate-spin" : ""}`} />
              </button>
            </div>

            {conversationClaim === "loading" ? (
              <SkeletonList rows={3} />
            ) : conversationClaim === "error" ? (
              <Failed
                what="Conversations"
                reason={threadsError || "The read failed without a reason."}
                onRetry={() => void loadThreads()}
              />
            ) : conversationClaim === "empty" ? (
              <ServerSaidNothing what="No conversations recorded in this project." />
            ) : (
              <ul className="space-y-1.5">
                {rows.map((row) => (
                  <li key={row.threadId}>
                    <button
                      type="button"
                      onClick={() => onOpenThread(row.threadId)}
                      className="w-full text-left rounded-xl border border-border/60 bg-card p-2.5 hover:border-primary/50 transition-colors"
                    >
                      <span className="block text-xs font-medium text-foreground truncate">
                        {row.displayName || "Conversation"}
                      </span>
                      <span className="block text-[11px] text-muted-foreground mt-0.5">
                        {row.relative || row.whenText} • <span className="font-mono">{row.threadId.slice(0, 6)}</span>
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}

        {/* FILES TAB */}
        {tab === "files" && (
          <div className="space-y-3 text-xs">
            <SourceUnavailable
              what={UNAVAILABLE_SOURCES.projectFiles.what}
              reason={UNAVAILABLE_SOURCES.projectFiles.reason}
              route={UNAVAILABLE_SOURCES.projectFiles.missingRoute}
            />
            <button
              type="button"
              onClick={() => onOpenView("files")}
              className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl border border-border text-xs font-medium hover:bg-muted"
            >
              <FileText className="size-3.5" />
              <span>Open Conversation Files View</span>
            </button>
          </div>
        )}

        {/* TASKS TAB */}
        {tab === "tasks" && (
          <div className="space-y-3">
            <TasksSection projectId={project.id} onOpenView={onOpenView} />
          </div>
        )}

        {/* SETTINGS TAB */}
        {tab === "settings" && (
          <div className="space-y-3 text-xs">
            <p className="text-muted-foreground text-[11px]">
              Manage project team, collaboration policy, and autonomy configuration.
            </p>
            <ProjectCrewPanel projectId={project.id} projectName={project.name} />
          </div>
        )}
      </div>
    </div>
  );
}

function TasksSection(props: { projectId: string; onOpenView: (view: WorkspaceView) => void }) {
  const [state, setState] = useState<Record<string, unknown> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const body = await get<Record<string, unknown>>(
        `/projects/${encodeURIComponent(props.projectId)}/state`,
      );
      setState(body && typeof body === "object" ? body : null);
      if (!body || typeof body !== "object") {
        setError("The server returned an unreadable project state.");
      }
    } catch (err) {
      setState(null);
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [props.projectId]);

  useEffect(() => {
    void load();
  }, [load]);

  const read = (key: string): number | null => {
    const value = state?.[key];
    return typeof value === "number" && Number.isFinite(value) ? value : null;
  };

  return (
    <div className="space-y-3 text-xs">
      <div className="flex items-center justify-between">
        <span className="font-semibold text-foreground flex items-center gap-1.5">
          <ListChecks className="size-3.5 text-primary" />
          <span>Task Counters</span>
        </span>
        <button
          type="button"
          onClick={() => void load()}
          disabled={loading}
          className="p-1 rounded-md text-muted-foreground hover:text-foreground hover:bg-muted"
          aria-label="Refresh task counters"
          title="Refresh task counters"
        >
          <RefreshCw className={`size-3 ${loading ? "animate-spin" : ""}`} />
        </button>
      </div>

      {loading && !state ? (
        <Loading what="Reading project task state..." />
      ) : error ? (
        <Failed what="Task state" reason={error} onRetry={() => void load()} />
      ) : (
        <div className="grid grid-cols-2 gap-2">
          <CountTile label="Active Tasks" value={read("active_tasks")} source="state.active_tasks" />
          <CountTile label="Blocked" value={read("blocked_tasks")} source="state.blocked_tasks" />
          <CountTile label="Completed" value={read("completed_tasks")} source="state.completed_tasks" />
          <CountTile label="Failed" value={read("failed_tasks")} source="state.failed_tasks" />
        </div>
      )}

      <SourceUnavailable
        what={UNAVAILABLE_SOURCES.projectTaskList.what}
        reason={UNAVAILABLE_SOURCES.projectTaskList.reason}
        route={UNAVAILABLE_SOURCES.projectTaskList.missingRoute}
      />

      <button
        type="button"
        onClick={() => props.onOpenView("kanban")}
        className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-xl border border-border text-xs font-semibold hover:bg-muted"
      >
        <ListChecks className="size-3.5" />
        <span>Open Company Kanban Board</span>
      </button>
    </div>
  );
}

function pathOf(action: QuickAction): string {
  const marker = "/api/projects/";
  const start = action.route.indexOf(marker);
  if (start < 0) return action.route.replace("/api", "");
  return action.route.slice(start + "/api".length);
}

function render(body: unknown): string {
  if (body === null) return "null (empty body)";
  if (typeof body === "string") return body;
  try {
    return JSON.stringify(body, null, 2);
  } catch {
    return String(body);
  }
}
