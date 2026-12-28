"use client";

import {
  ChevronRight,
  ChevronDown,
  FolderOpen,
  MessageSquare,
  Plus,
  Code2,
  FileText,
  ListTodo,
  Brain,
  PanelRight,
  SlidersHorizontal,
} from "lucide-react";
import { type BotProfile, botDisplayName, botInitials } from "@/types/bots";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import type { Project } from "@/lib/projects";
import { botDetailUrl, type WorkspaceView } from "@/lib/workspace-view";
import { botPresence, conversationTitle, dedupeBots, projectStatusText } from "@/lib/chat-shell";
import { BotGlyph, LeadGlyph, PresenceLine, PresenceDot } from "./Honest";
import { BotDropdownMenu } from "./BotDropdownMenu";
import { ProjectDropdownMenu } from "./ProjectDropdownMenu";
import type { Thread } from "@/types/chat";

export type WorkspaceContextTab = "conversation" | "files" | "tasks" | "knowledge" | "agent";

export interface ProjectContextHeaderProps {
  bot: BotProfile | null;
  bots: BotProfile[];
  project: Project | null;
  /** True when a project is selected but its name could not be resolved. */
  projectKnown: boolean;
  thread: Thread | null;
  threads?: Thread[];
  projects: Project[];
  projectThreadCount?: number | null;
  onSwitchProject: (projectId: string | null) => void;
  onSelectBot: (bot: BotProfile | null) => void;
  onSelectThread?: (threadId: string) => void;
  onNewConversation: (projectId: string | null) => void;
  onNewProject?: () => void;
  onOpenView: (view: WorkspaceView) => void;
  /**
   * Open the selected project's full read (Projects ΓåÆ drill-down).
   *
   * The header already offers the in-chat inspector through
   * `onToggleInspector`; this is the way out to the *whole* project from the
   * conversation you are reading it from.
   */
  onOpenProjectDetails?: (projectId: string) => void;
  activeTab?: WorkspaceContextTab;
  onTabChange?: (tab: WorkspaceContextTab) => void;
  onToggleInspector?: () => void;
  inspectorOpen?: boolean;
}

export function ProjectContextHeader(props: ProjectContextHeaderProps) {
  const {
    bot,
    bots,
    project,
    projectKnown,
    thread,
    threads = [],
    projects,
    onSwitchProject,
    onSelectBot,
    onSelectThread,
    onNewConversation,
    onNewProject,
    onOpenView,
    onOpenProjectDetails,
    activeTab = "conversation",
    onTabChange,
    onToggleInspector,
    inspectorOpen = false,
  } = props;

  const presence = bot
    ? botPresence(bot)
    : { state: "unrecorded" as const, label: `${DEFAULT_AGENT_NAME} auto-routes`, raw: null };
  const title = conversationTitle(thread);
  // The roster is assembled from more than one source and can carry the same
  // bot twice; two rows for one bot both claim the selection.
  const rosterBots = dedupeBots(bots);

  const projectThreads = project ? threads.filter((t) => t.projectId === project.id) : [];

  return (
    <div
      className="border-b border-border/60 bg-card/30 shrink-0 select-none"
      data-shell="project-context"
      data-lion-pet-keepout=""
    >
      {/* ΓöÇΓöÇ Top Row: Agent Profile & Project Chip ΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇΓöÇ */}
      <div className="px-4 pt-3 pb-2 flex items-center justify-between gap-4 flex-wrap">
        {/* Active Agent Info with Bot Dropdown */}
        <BotDropdownMenu
          bots={rosterBots}
          activeBot={bot}
          onSelectBot={onSelectBot}
          onNewConversation={() => onNewConversation(project?.id ?? null)}
          onNewProject={onNewProject || (() => onOpenView("projects"))}
          /**
           * The row is drawn unconditionally by the menu, so an empty handler
           * is a dead control rather than a hidden one. A bot's conversations
           * live on its own page (`/bots/:name` - Groups & rooms, direct
           * messages), a real route reached by URL like every other bot-page
           * link. With no bot selected there is no such page; the Messages
           * workspace is the conversations view, so the row still lands.
           */
          onViewConversations={() => {
            if (bot) window.location.assign(botDetailUrl(bot.name));
            else onOpenView("messages");
          }}
          onViewProjects={() => onOpenView("projects")}
          onOpenSettings={() => onOpenView("bots")}
          onOpenView={onOpenView}
        >
          <div className="flex items-center gap-3 p-1 rounded-2xl hover:bg-card/80 transition-colors cursor-pointer group">
            <div className="size-10 rounded-2xl bg-gradient-to-br from-indigo-500/20 to-blue-500/20 text-primary border border-primary/30 flex items-center justify-center font-bold text-sm elev-1 shrink-0">
              {bot?.avatar ? (
                <span className="text-base">{bot.avatar}</span>
              ) : bot ? (
                <Code2 className="size-5 text-primary" />
              ) : (
                /* The default agent's own face: the lion, sized to sit inside
                   the 40px tile the way an emoji avatar does. Decorative - the
                   name and role sit beside it. */
                <img
                  src={DEFAULT_AGENT_AVATAR}
                  alt=""
                  className="size-10 rounded-md object-cover ring-1 ring-white/15"
                />
              )}
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-sm text-foreground truncate">
                  {bot ? botDisplayName(bot) : DEFAULT_AGENT_NAME}
                </span>
                <ChevronDown className="size-3 text-muted-foreground group-hover:text-foreground transition-transform" />
                <span className="inline-flex items-center gap-1 text-[11px] font-medium text-emerald-500 shrink-0">
                  <PresenceDot view={presence} />
                  <span className="text-[11px]">
                    {presence.state === "recent"
                      ? "Online"
                      : presence.state === "idle"
                        ? "Idle"
                        : "Ready"}
                  </span>
                </span>
              </div>
              <p className="text-[11px] text-muted-foreground truncate">
                {bot?.role || (bot ? "Autonomous Specialist" : "Orchestrator & Lead Planner")}
                {" ┬╖ "}
                {/* The pinned bot is only identifiable with its model: two
                    bots can share a display name, and an absent model is
                    named rather than left as a blank that reads as a failed
                    read. */}
                <span data-pinned-model={bot?.model ? bot.model : "not-reported"}>
                  {bot?.model ? bot.model : "model not reported"}
                </span>
              </p>
            </div>
          </div>
        </BotDropdownMenu>

        {/* Project Selector Badge & Actions */}
        <div className="flex items-center gap-2 ml-auto">
          {/* Project Chip with Dropdown */}
          <ProjectDropdownMenu
            project={project}
            projects={projects}
            projectThreads={projectThreads}
            activeThreadId={thread?.thread_id}
            onSwitchProject={onSwitchProject}
            onNewConversation={onNewConversation}
            showConversationProjectPicker
            botName={bot?.name ?? null}
            botLabel={bot ? botDisplayName(bot) : DEFAULT_AGENT_NAME}
            onNewProject={onNewProject}
            onSelectThread={onSelectThread}
            onOpenOverview={onToggleInspector || (() => onOpenView("projects"))}
            /* No fallback here on purpose: a bare view switch would show the
               "Full project details" item and then open the project *list*,
               which is not what the label promises. Without a real handler the
               item is not offered at all. */
            {...(onOpenProjectDetails ? { onOpenDetails: onOpenProjectDetails } : {})}
            onOpenFiles={() => onTabChange?.("files")}
            onOpenTasks={() => onTabChange?.("tasks")}
            onOpenKnowledge={() => onTabChange?.("knowledge")}
            onOpenSettings={() => onOpenView("projects")}
            onOpenView={onOpenView}
          />

          {/* Toggle Right Inspector Panel */}
          {project && onToggleInspector && (
            <button
              type="button"
              onClick={onToggleInspector}
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl border text-xs font-medium transition-all elev-1 cursor-pointer ${
                inspectorOpen
                  ? "bg-primary text-primary-foreground border-primary elev-1"
                  : "border-border/70 bg-card/60 hover:bg-muted text-muted-foreground hover:text-foreground"
              }`}
              title={inspectorOpen ? "Close Project Inspector" : "Open Project Inspector"}
              aria-label="Toggle Project Inspector"
            >
              <PanelRight className="size-3.5" />
              <span className="hidden sm:inline">Project Details</span>
            </button>
          )}

          {/* New Conversation Button */}
          <button
            type="button"
            onClick={() => onNewConversation(project?.id ?? null)}
            className="flex items-center gap-1 px-2.5 py-1.5 rounded-xl border border-border/70 bg-card/60 hover:bg-muted text-foreground text-xs font-medium transition-colors elev-1 cursor-pointer"
            title="Start new conversation"
          >
            <Plus className="size-3.5" />
            <span className="hidden sm:inline">New</span>
          </button>
        </div>
      </div>

      {/* ΓöÇΓöÇ Breadcrumb invariant row (Strict adherence to chat-shell-breadcrumb test) ΓöÇΓöÇ */}
      {/* No "ALPHA" wordmark leads this row. The product name is already in the
          browser tab, the favicon and the sidebar rail, so it was a fourth
          spelling of a name the reader could not act on ΓÇö while costing the
          breadcrumb its first segment and a separator. The row now opens on the
          thing it is actually for: which agent, which project, which thread. */}
      <div className="px-4 pb-1 text-[11px] text-muted-foreground flex items-center gap-1.5 overflow-hidden">
        {/* bot segment */}
        {bot ? (
          <span className="flex items-center gap-1.5 min-w-0">
            <BotGlyph initials={botInitials(bot)} avatar={bot.avatar} presence={presence} />
            <span className="text-[11px] font-semibold truncate max-w-32">
              {botDisplayName(bot)}
            </span>
            <PresenceLine view={presence} />
          </span>
        ) : (
          <span className="flex items-center gap-1.5 min-w-0">
            <LeadGlyph />
            <span className="text-[11px] font-semibold shrink-0">{DEFAULT_AGENT_NAME}</span>
            <span className="text-[11px] text-muted-foreground truncate min-w-0">
              auto-routes, sees every conversation
            </span>
          </span>
        )}

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        {/* project segment */}
        <span className="flex items-center gap-1 min-w-0">
          <FolderOpen className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {project ? (
            <span
              className="text-[11px] font-medium truncate max-w-40"
              title={`${project.name} ΓÇö status: ${projectStatusText(project.status)}`}
            >
              {project.name}
            </span>
          ) : projectKnown ? (
            <span className="text-[11px] text-muted-foreground italic">No project</span>
          ) : (
            <span className="text-[11px] text-destructive italic">
              project not in the loaded list
            </span>
          )}
        </span>

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        {/* conversation title segment */}
        <span className="flex items-center gap-1 min-w-0">
          <MessageSquare className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {title ? (
            <span className="text-[11px] truncate max-w-56" title={title}>
              {title}
            </span>
          ) : (
            <span className="text-[11px] text-muted-foreground italic">New conversation</span>
          )}
        </span>
      </div>

      {/* ΓöÇΓöÇ Workspace Context Tabs (Conversation | Files | Tasks | Knowledge) ΓöÇΓöÇ */}
      <div className="px-4 flex items-center gap-6 text-xs font-medium border-t border-border/40 mt-1">
        <button
          type="button"
          onClick={() => onTabChange?.("conversation")}
          className={`py-2 border-b-2 transition-all flex items-center gap-1.5 cursor-pointer ${
            activeTab === "conversation"
              ? "border-primary text-primary font-semibold"
              : "border-transparent text-muted-foreground hover:text-foreground"
          }`}
        >
          <MessageSquare className="size-3.5" />
          <span>Conversation</span>
        </button>

        <button
          type="button"
          onClick={() => onTabChange?.("files")}
          className={`py-2 border-b-2 transition-all flex items-center gap-1.5 cursor-pointer ${
            activeTab === "files"
              ? "border-primary text-primary font-semibold"
              : "border-transparent text-muted-foreground hover:text-foreground"
          }`}
        >
          <FileText className="size-3.5" />
          <span>Files</span>
        </button>

        <button
          type="button"
          onClick={() => onTabChange?.("tasks")}
          className={`py-2 border-b-2 transition-all flex items-center gap-1.5 cursor-pointer ${
            activeTab === "tasks"
              ? "border-primary text-primary font-semibold"
              : "border-transparent text-muted-foreground hover:text-foreground"
          }`}
        >
          <ListTodo className="size-3.5" />
          <span>Tasks</span>
        </button>

        <button
          type="button"
          onClick={() => onTabChange?.("knowledge")}
          className={`py-2 border-b-2 transition-all flex items-center gap-1.5 cursor-pointer ${
            activeTab === "knowledge"
              ? "border-primary text-primary font-semibold"
              : "border-transparent text-muted-foreground hover:text-foreground"
          }`}
        >
          <Brain className="size-3.5" />
          <span>Knowledge</span>
        </button>

        {/* This row is a *context* switcher: conversation, files, tasks and
              knowledge each render a panel inside this view. "Agent" used to
              be a fifth member of that row, but `ChatView` only branches on
              files/tasks/knowledge, so selecting it fell through to the
              conversation branch ΓÇö the tab lit up and the chat stayed on
              screen, with no panel behind the label. There is a real Agents
              surface, so the control navigates to it instead of pretending a
              panel exists. */}
        <button
          type="button"
          onClick={() => onOpenView("agents")}
          title="Open the Agents view"
          className="py-2 border-b-2 border-transparent text-muted-foreground hover:text-foreground transition-all flex items-center gap-1.5 cursor-pointer"
        >
          <SlidersHorizontal className="size-3.5" />
          <span>Agent</span>
        </button>
      </div>
    </div>
  );
}
