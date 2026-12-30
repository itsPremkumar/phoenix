"use client";

import {
  Check,
  ChevronDown,
  ChevronRight,
  FileText,
  Folder,
  FolderPlus,
  FolderSearch,
  ListTodo,
  MessageSquare,
  Plus,
  RefreshCw,
  Search,
  Settings,
  SquareStack,
} from "lucide-react";
import type React from "react";
import { useEffect, useRef, useState } from "react";
import { pluralCount, projectStatusText } from "@/lib/chat-shell";
import { projectOptionLabel } from "@/lib/project-labels";
import { listBotProjects, type Project } from "@/lib/projects";
import { threadTitle } from "@/lib/threads-ext";
import { useFloatingMenu } from "@/lib/use-floating-menu";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { Thread } from "@/types/chat";
import { FloatingMenuDialog } from "./FloatingMenuDialog";

const PROJECT_MENU_WIDTH = 320;

export interface ProjectDropdownMenuProps {
  project: Project | null;
  projects: Project[];
  /** Conversations belonging to this project (or all conversations if needed). */
  projectThreads?: Thread[] | undefined;
  activeThreadId?: string | null | undefined;
  onSwitchProject: (projectId: string | null) => void;
  onNewConversation: (projectId: string | null) => void;
  /** Show the searchable conversation scope picker beside the composer. */
  showConversationProjectPicker?: boolean;
  /** Keep only scope selection and new-chat actions for the composer chip. */
  scopeOnly?: boolean;
  /** Ask before reassigning a conversation that already contains messages. */
  conversationHasMessages?: boolean;
  /** Hide project switching in project-row menus that already identify a project. */
  hideProjectSwitch?: boolean;
  /** Limit the picker to projects this agent is staffed on. */
  botName?: string | null;
  botLabel?: string | null;
  onNewProject?: (() => void) | undefined;
  onSelectThread?: ((threadId: string) => void) | undefined;
  onOpenOverview?: (() => void) | undefined;
  /**
   * Open this project's *full* read — the Projects view's drill-down, which
   * re-reads every route the Gateway holds for the project.
   *
   * Distinct from `onOpenOverview`, which toggles the in-chat inspector beside
   * the transcript: one is a summary next to the conversation, the other is the
   * whole project. The id is passed in so the caller never re-derives which
   * project the menu was opened for.
   */
  onOpenDetails?: (projectId: string) => void;
  onOpenFiles?: (() => void) | undefined;
  onOpenTasks?: (() => void) | undefined;
  onOpenKnowledge?: (() => void) | undefined;
  onOpenSettings?: (() => void) | undefined;
  /**
   * Withhold the "Files & Knowledge" item.
   *
   * The Files plane is *conversation*-scoped (`FilesSection` reads one thread's
   * workspace); the Gateway has no project-scoped files read. Inside a project
   * row's menu the item therefore had one way to work — move the active
   * conversation into that project first, which is a mutation the label never
   * mentioned. A project row must not offer it at all; the chat header's own
   * menu, whose subject *is* the current conversation, keeps it.
   */
  hideFiles?: boolean | undefined;
  onOpenView?: ((view: WorkspaceView) => void) | undefined;
  /** Extra sizing and layout classes for the trigger button. */
  triggerClassName?: string | undefined;
  children?: React.ReactNode;
}

export function ProjectDropdownMenu({
  project,
  projects,
  projectThreads = [],
  activeThreadId,
  onSwitchProject,
  onNewConversation,
  showConversationProjectPicker = false,
  scopeOnly = false,
  conversationHasMessages = false,
  hideProjectSwitch = false,
  botName = null,
  botLabel = null,
  onNewProject,
  onSelectThread,
  onOpenOverview,
  onOpenDetails,
  onOpenFiles,
  onOpenTasks,
  onOpenSettings,
  onOpenView,
  hideFiles,
  triggerClassName,
  children,
}: ProjectDropdownMenuProps) {
  const [open, setOpen] = useState(false);
  const [conversationsOpen, setConversationsOpen] = useState(false);
  const [switchOpen, setSwitchOpen] = useState(false);
  const [projectSearch, setProjectSearch] = useState("");
  const [pendingProjectChange, setPendingProjectChange] = useState<{
    projectId: string | null;
    label: string;
  } | null>(null);
  const [membershipRefresh, setMembershipRefresh] = useState(0);
  const [membership, setMembership] = useState<
    | { botName: string; state: "loading" }
    | { botName: string; state: "loaded"; projectIds: ReadonlySet<string> }
    | { botName: string; state: "error"; message: string }
    | null
  >(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDialogElement>(null);

  const { panel, close } = useFloatingMenu(triggerRef, panelRef, {
    open,
    setOpen,
    panelWidth: PROJECT_MENU_WIDTH,
  });

  const projectName = project ? projectOptionLabel(project, projects) : "No project";
  const threadCount = projectThreads.length;
  const triggerName = scopeOnly
    ? `Composer project: ${project ? projectName : "No project"}`
    : showConversationProjectPicker
      ? `Conversation project: ${projectName}`
      : `Project options for ${projectName}`;

  useEffect(() => {
    if (!open || !showConversationProjectPicker || !botName) return undefined;
    let live = true;
    setMembership({ botName, state: "loading" });
    listBotProjects(botName).then(
      (rows) => {
        if (!live) return;
        setMembership({
          botName,
          state: "loaded",
          projectIds: new Set(rows.map((row) => row.id)),
        });
      },
      (error: unknown) => {
        if (!live) return;
        setMembership({
          botName,
          state: "error",
          message: error instanceof Error ? error.message : "Project membership could not be read.",
        });
      },
    );
    return () => {
      live = false;
    };
  }, [botName, membershipRefresh, open, showConversationProjectPicker]);

  useEffect(() => {
    if (open) {
      setProjectSearch("");
      setPendingProjectChange(null);
    }
  }, [botName, open]);

  const requestProjectChange = (projectId: string | null) => {
    if ((project?.id ?? null) === projectId) {
      setPendingProjectChange(null);
      close();
      return;
    }

    const nextProject = projectId ? projects.find((candidate) => candidate.id === projectId) : null;
    const label = nextProject ? projectOptionLabel(nextProject, projects) : "No project";
    if (scopeOnly && conversationHasMessages) {
      setPendingProjectChange({ projectId, label });
      return;
    }

    close();
    onSwitchProject(projectId);
  };

  const membershipForBot =
    botName && membership?.botName === botName && membership.state === "loaded"
      ? membership.projectIds
      : null;
  const membershipPending =
    Boolean(botName) &&
    showConversationProjectPicker &&
    (membership?.botName !== botName || membership.state === "loading");
  const membershipError =
    botName && membership?.botName === botName && membership.state === "error"
      ? membership.message
      : null;
  const selectableProjects = !botName
    ? projects
    : membershipForBot
      ? projects.filter((candidate) => membershipForBot.has(candidate.id))
      : [];
  const normalizedSearch = projectSearch.trim().toLocaleLowerCase();
  const matchingProjects = selectableProjects.filter((candidate) =>
    `${candidate.name} ${projectOptionLabel(candidate, projects)}`
      .toLocaleLowerCase()
      .includes(normalizedSearch),
  );
  const projectChoices = (
    <div className="max-h-44 space-y-0.5 overflow-y-auto">
      <button
        type="button"
        aria-pressed={project === null}
        onClick={() => requestProjectChange(null)}
        className={`flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left text-xs ${project === null ? "bg-primary/10 text-primary" : "text-foreground hover:bg-muted/70"}`}
      >
        <MessageSquare className="size-3.5 shrink-0" />
        <span className="flex-1">No project · standalone chat</span>
        {project === null && <Check className="size-3.5" aria-label="Selected" />}
      </button>
      {membershipPending ? (
        <p role="status" className="p-2 text-[11px] text-muted-foreground">
          Loading projects for {botLabel || botName}…
        </p>
      ) : membershipError ? (
        <div className="p-2 text-[11px] text-destructive">
          <p>Projects for {botLabel || botName} could not be loaded.</p>
          <p className="text-muted-foreground">{membershipError}</p>
          <button
            type="button"
            onClick={() => setMembershipRefresh((value) => value + 1)}
            className="font-semibold text-primary"
          >
            Retry
          </button>
        </div>
      ) : matchingProjects.length > 0 ? (
        matchingProjects.map((candidate) => {
          const isCurrent = project?.id === candidate.id;
          return (
            <button
              key={candidate.id}
              type="button"
              aria-pressed={isCurrent}
              onClick={() => requestProjectChange(candidate.id)}
              className={`flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left text-xs ${isCurrent ? "bg-primary/10 text-primary" : "text-foreground hover:bg-muted/70"}`}
            >
              <Folder className="size-3.5 shrink-0 text-primary" />
              <span className="min-w-0 flex-1 truncate">
                {projectOptionLabel(candidate, projects)}
              </span>
              <span className="text-[11px] text-muted-foreground">
                {projectStatusText(candidate.status)}
              </span>
              {isCurrent && <Check className="size-3.5" aria-label="Selected" />}
            </button>
          );
        })
      ) : (
        <p className="p-2 text-[11px] text-muted-foreground">
          {normalizedSearch
            ? "No assigned projects match that search."
            : botName
              ? `No projects are assigned to ${botLabel || botName} yet.`
              : "No projects are available yet."}
        </p>
      )}
    </div>
  );

  return (
    <div className="relative inline-block text-left">
      {children ? (
        /* The custom trigger the rail passes in.
         *
         * This was a bare `<div onClick>`, which is not a control: it is not
         * focusable, it cannot be opened from the keyboard, and a screen reader
         * announces it as an unnamed group. It is a real `<button>` now, with
         * `aria-haspopup` and `aria-expanded` like the `else` branch below.
         * Tailwind's preflight leaves buttons chrome-free, so the trigger
         * classes passed in still decide the look. */
        <button
          ref={triggerRef}
          type="button"
          aria-haspopup="dialog"
          aria-expanded={open}
          aria-label={triggerName}
          onClick={() => setOpen((v) => !v)}
          className={`cursor-pointer inline-flex items-center justify-center rounded p-1 text-left text-muted-foreground hover:text-foreground opacity-60 group-hover:opacity-100 transition-opacity ${triggerClassName ?? ""}`}
        >
          {children}
        </button>
      ) : (
        <button
          ref={triggerRef}
          type="button"
          onClick={() => setOpen((v) => !v)}
          className={`flex min-w-0 items-center gap-2 px-3 py-1.5 rounded-xl border border-border/70 bg-card/60 hover:bg-card text-xs transition-all elev-1 cursor-pointer group ${triggerClassName ?? ""}`}
          title={
            scopeOnly
              ? `Choose project or standalone chat: ${project ? projectName : "No project"}`
              : triggerName
          }
          aria-label={triggerName}
          aria-haspopup="dialog"
          aria-expanded={open}
        >
          <Folder className="size-3.5 text-primary shrink-0" />
          {scopeOnly && (
            <span className="shrink-0 text-[11px] font-medium text-muted-foreground">Project</span>
          )}
          <span className="min-w-0 max-w-40 truncate font-semibold text-foreground">
            {scopeOnly && !project ? "No project" : projectName}
          </span>
          {!scopeOnly && (
            <span className="hidden shrink-0 text-[11px] text-muted-foreground sm:inline">
              • {project ? pluralCount(threadCount, "chat") : "No project"}
            </span>
          )}
          <ChevronDown
            className={`size-3 text-muted-foreground transition-transform dur-fast ${
              open ? "rotate-180 text-foreground" : "group-hover:text-foreground"
            }`}
          />
        </button>
      )}

      {open && (
        <FloatingMenuDialog
          panel={panel}
          panelRef={panelRef}
          width={PROJECT_MENU_WIDTH}
          label={
            showConversationProjectPicker
              ? `Choose conversation project: ${projectName}`
              : `Options for ${projectName}`
          }
        >
          {showConversationProjectPicker && (
            <section className="p-2" aria-label="Conversation project selection">
              <div className="mb-2 flex items-center justify-between gap-2 text-xs font-semibold text-foreground">
                <span className="truncate">
                  {botName ? `${botLabel || botName} projects` : "Choose a project"}
                </span>
                {botName && (
                  <button
                    type="button"
                    onClick={() => setMembershipRefresh((value) => value + 1)}
                    disabled={membershipPending}
                    aria-label={`Refresh projects for ${botLabel || botName}`}
                    className="rounded p-1 text-muted-foreground hover:text-foreground disabled:opacity-50"
                  >
                    <RefreshCw className={`size-3.5 ${membershipPending ? "animate-spin" : ""}`} />
                  </button>
                )}
              </div>
              {pendingProjectChange && (
                <div
                  role="group"
                  aria-label="Confirm conversation project change"
                  className="mt-2 rounded-xl border border-primary/25 bg-primary/5 p-3"
                >
                  <p className="text-xs font-semibold text-foreground">
                    Change this conversation’s project?
                  </p>
                  <p className="mt-1 truncate text-xs font-medium text-foreground">
                    {pendingProjectChange.label}
                  </p>
                  <p className="mt-1 text-[11px] leading-4 text-muted-foreground">
                    Its messages stay in this conversation. Only the project assignment changes.
                  </p>
                  <div className="mt-2 flex justify-end gap-2">
                    <button
                      type="button"
                      onClick={() => setPendingProjectChange(null)}
                      className="min-h-8 rounded-lg px-2.5 text-xs font-medium text-muted-foreground hover:bg-muted hover:text-foreground"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        const nextProjectId = pendingProjectChange.projectId;
                        setPendingProjectChange(null);
                        close();
                        onSwitchProject(nextProjectId);
                      }}
                      className="min-h-8 rounded-lg bg-primary px-2.5 text-xs font-semibold text-primary-foreground hover:bg-primary/90"
                    >
                      Move conversation
                    </button>
                  </div>
                </div>
              )}

              {!pendingProjectChange && (
                <>
                  <div className="mt-2 flex items-center gap-2 rounded-lg border border-border bg-background px-2 py-1.5">
                    <Search className="size-3.5 text-muted-foreground" aria-hidden="true" />
                    <input
                      type="search"
                      aria-label="Search projects"
                      placeholder="Search projects..."
                      value={projectSearch}
                      onChange={(event) => setProjectSearch(event.target.value)}
                      className="min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none"
                    />
                  </div>

                  <div role="group" aria-label="Available projects" className="mt-2">
                    {projectChoices}
                  </div>
                </>
              )}

              {!pendingProjectChange && (
                <>
                  {project &&
                    botName &&
                    !membershipPending &&
                    !membershipError &&
                    membershipForBot &&
                    !membershipForBot.has(project.id) && (
                      <p className="mt-2 text-[11px] text-amber-700 dark:text-amber-300">
                        This chat is currently in{" "}
                        <span className="font-medium text-foreground">
                          {projectOptionLabel(project, projects)}
                        </span>
                        , which is not assigned to {botLabel || botName}. Choose an assigned project
                        or move it to No project.
                      </p>
                    )}

                  {scopeOnly && project && (
                    <button
                      type="button"
                      onClick={() => {
                        close();
                        onNewConversation(project.id);
                      }}
                      className="mt-2 flex min-h-9 w-full items-center justify-center gap-1.5 rounded-lg bg-primary px-2 text-xs font-semibold text-primary-foreground hover:bg-primary/90"
                    >
                      <Plus className="size-3.5" />
                      <span className="min-w-0 truncate">New conversation in {project.name}</span>
                    </button>
                  )}

                  <div className="mt-2 flex gap-1.5 border-t border-border/60 pt-2">
                    <button
                      type="button"
                      onClick={() => {
                        close();
                        onNewConversation(null);
                      }}
                      className="flex min-h-8 flex-1 items-center justify-center gap-1 rounded-lg border border-border/70 px-1.5 text-[11px] font-medium text-foreground hover:bg-muted"
                    >
                      <MessageSquare className="size-3.5 text-primary" />
                      New standalone chat
                    </button>
                    {onNewProject && (
                      <button
                        type="button"
                        onClick={() => {
                          close();
                          onNewProject();
                        }}
                        className="flex min-h-8 flex-1 items-center justify-center gap-1 rounded-lg border border-border/70 px-1.5 text-[11px] font-medium text-foreground hover:bg-muted"
                      >
                        <FolderPlus className="size-3.5 text-primary" />
                        New project
                      </button>
                    )}
                  </div>
                </>
              )}
            </section>
          )}

          {/* Active Project Summary Header */}
          {!showConversationProjectPicker && !hideProjectSwitch && (
            <div className="px-2.5 py-2 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <div className="size-8 rounded-lg bg-primary/10 text-primary flex items-center justify-center shrink-0 border border-primary/20">
                  <Folder className="size-4" />
                </div>
                <div className="min-w-0">
                  <span className="font-semibold text-xs text-foreground block truncate">
                    {projectName}
                  </span>
                  <span className="text-[11px] text-muted-foreground block truncate">
                    {project
                      ? `${pluralCount(threadCount, "conversation")} in project`
                      : "Individual chat outside any project"}
                  </span>
                </div>
              </div>
              {project && (
                <span className="text-[11px] px-2 py-0.5 rounded-full bg-primary/10 text-primary font-semibold uppercase tracking-wider shrink-0">
                  {projectStatusText(project.status)}
                </span>
              )}
            </div>
          )}

          {/* Core Project Actions (Items required by User Specification Point 8) */}
          {!scopeOnly && (
            <div className="py-1 space-y-0.5">
              {/* 1. Project Overview */}
              {project && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    if (onOpenOverview) onOpenOverview();
                    else if (onOpenView) onOpenView("projects");
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                >
                  <SquareStack className="size-3.5 text-primary shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">Project overview</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      Inspect goals, instructions & details
                    </span>
                  </div>
                </button>
              )}

              {/* 1b. The whole project, not the summary beside the transcript.
                "Project overview" toggles the in-chat inspector; this leaves the
                conversation and opens the Projects view's own drill-down, which
                re-reads every route the Gateway holds for this project. Two
                controls that both said "details" would be indistinguishable, so
                each names what it actually opens. */}
              {project && onOpenDetails && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    onOpenDetails(project.id);
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                >
                  <FolderSearch className="size-3.5 text-primary shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">Full project details</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      Staff, crew, runs, memory & health
                    </span>
                  </div>
                </button>
              )}

              {/* 2. New Conversation */}
              {project && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    onNewConversation(project ? project.id : null);
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-primary/10 hover:text-primary transition-colors cursor-pointer"
                >
                  <Plus className="size-3.5 text-primary shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">New conversation</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      {project ? `Start chat inside ${project.name}` : "Start standalone chat"}
                    </span>
                  </div>
                </button>
              )}

              {/* 3. Existing Project Conversations */}
              {project && (
                <div className="rounded-lg transition-colors">
                  <button
                    type="button"
                    onClick={() => setConversationsOpen((v) => !v)}
                    className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <MessageSquare className="size-3.5 text-muted-foreground shrink-0" />
                      <div className="min-w-0">
                        <span className="font-medium block truncate">
                          Existing project conversations
                        </span>
                        <span className="text-[11px] text-muted-foreground block truncate">
                          {threadCount > 0
                            ? `${pluralCount(threadCount, "conversation")} recorded`
                            : "No chats in this project yet"}
                        </span>
                      </div>
                    </div>
                    <ChevronRight
                      className={`size-3 text-muted-foreground transition-transform shrink-0 ${
                        conversationsOpen ? "rotate-90" : ""
                      }`}
                    />
                  </button>

                  {conversationsOpen && (
                    <div className="ml-5 pl-2 border-l border-border/70 my-1 space-y-0.5 max-h-40 overflow-y-auto">
                      {projectThreads.length === 0 ? (
                        <p className="px-2 py-1 text-[11px] text-muted-foreground italic">
                          No conversations in this project yet.
                        </p>
                      ) : (
                        projectThreads.map((t) => {
                          const isCurrent = t.thread_id === activeThreadId;
                          const title = threadTitle(t as unknown as Record<string, unknown>);
                          return (
                            <button
                              key={t.thread_id}
                              type="button"
                              onClick={() => {
                                close();
                                onSelectThread?.(t.thread_id);
                              }}
                              className={`w-full flex items-center gap-2 px-2 py-1 rounded-md text-left text-[11px] transition-colors cursor-pointer ${
                                isCurrent
                                  ? "bg-primary text-primary-foreground font-semibold"
                                  : "text-muted-foreground hover:text-foreground hover:bg-muted/50"
                              }`}
                            >
                              <MessageSquare className="size-3 shrink-0" />
                              <span className="truncate flex-1">{title}</span>
                            </button>
                          );
                        })
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* 4. Files & Knowledge — withheld in a project row (see `hideFiles`). */}
              {!hideFiles && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    if (onOpenFiles) onOpenFiles();
                    else if (onOpenView) onOpenView("files");
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                >
                  <FileText className="size-3.5 text-muted-foreground shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">Files &amp; Knowledge</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      Inspect workspace documents &amp; memory
                    </span>
                  </div>
                </button>
              )}

              {/* 5. Tasks */}
              {project && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    if (onOpenTasks) onOpenTasks();
                    else if (onOpenView) onOpenView("kanban");
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                >
                  <ListTodo className="size-3.5 text-muted-foreground shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">Tasks</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      View project kanban & backlog
                    </span>
                  </div>
                </button>
              )}

              {/* 6. Project Settings */}
              {project && (
                <button
                  type="button"
                  onClick={() => {
                    close();
                    if (onOpenSettings) onOpenSettings();
                    else if (onOpenView) onOpenView("projects");
                  }}
                  className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left text-xs text-foreground hover:bg-muted/70 transition-colors cursor-pointer"
                >
                  <Settings className="size-3.5 text-muted-foreground shrink-0" />
                  <div className="min-w-0 flex-1">
                    <span className="font-medium block truncate">Project settings</span>
                    <span className="text-[11px] text-muted-foreground block truncate">
                      Edit instructions, members & status
                    </span>
                  </div>
                </button>
              )}
            </div>
          )}

          {/* Switch Project Submenu */}
          {!showConversationProjectPicker && (
            <div className="pt-1.5">
              <button
                type="button"
                onClick={() => setSwitchOpen((v) => !v)}
                className="w-full flex items-center justify-between px-2 py-1 text-[11px] font-semibold text-muted-foreground uppercase tracking-wide hover:text-foreground transition-colors cursor-pointer"
              >
                <span>Switch Project ({projects.length})</span>
                <ChevronRight
                  className={`size-3 transition-transform ${switchOpen ? "rotate-90" : ""}`}
                />
              </button>

              {switchOpen && <div className="mt-1">{projectChoices}</div>}
            </div>
          )}
        </FloatingMenuDialog>
      )}
    </div>
  );
}
