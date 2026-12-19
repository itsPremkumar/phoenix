"use client";

/**
 * The chat header: identity, project, status and actions - and nothing else.
 *
 * It is the identity half of the old `ProjectContextHeader`, which also owned
 * the Conversation/Files/Tasks/Knowledge/Agent tab row. That row now lives in
 * `ChatInspector`, so the header cannot switch the main column any more; it
 * keeps the agent and project menus, the breadcrumb, the inspector toggle and
 * the new-conversation action. The project menu's Files/Tasks/Knowledge items
 * still route through `onTabChange`, which now selects an inspector tab.
 *
 * The markup follows `ProjectContextHeader` deliberately: the same identity
 * tile, presence line, breadcrumb and menus, so this is a move of the header's
 * responsibilities rather than a second, differently-behaving header. It keeps
 * `data-shell="project-context"` and the companion keep-out attribute the lion
 * pet measures.
 */

import {
  ChevronRight,
  ChevronDown,
  FolderOpen,
  MessageSquare,
  Plus,
  Code2,
  PanelRight,
} from "lucide-react";
import { type BotProfile, botDisplayName, botInitials } from "@/types/bots";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import type { Project } from "@/lib/projects";
import type { WorkspaceView } from "@/lib/workspace-view";
import {
  botPresence,
  conversationTitle,
  pluralCount,
  presenceLabel,
  projectStatusText,
} from "@/lib/chat-shell";
import { BotGlyph, LeadGlyph, PresenceLine, PresenceDot } from "@/components/chat-shell/Honest";
import { BotDropdownMenu } from "@/components/chat-shell/BotDropdownMenu";
import { ProjectDropdownMenu } from "@/components/chat-shell/ProjectDropdownMenu";
import type { Thread } from "@/types/chat";
import type { ChatInspectorTab } from "./ChatInspector";

export interface ChatHeaderProps {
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
  /** Open the selected project's full read (Projects → drill-down). */
  onOpenProjectDetails?: (projectId: string) => void;
  /** Select an inspector tab from the project menu. */
  onTabChange?: (tab: ChatInspectorTab) => void;
  onToggleInspector?: () => void;
  inspectorOpen?: boolean;
  /**
   * Content waiting behind the toggle. The workspace effect selects the Agent
   * tab when a turn produces files/commands/pages/artifacts, but below `xl` the
   * inspector is the modal sheet and must not open itself; this count is how
   * the reader sees that something is waiting.
   */
  inspectorBadge?: number | null;
}

export function ChatHeader(props: ChatHeaderProps) {
  const {
    bot,
    bots,
    project,
    projectKnown,
    thread,
    threads = [],
    projects,
    projectThreadCount,
    onSwitchProject,
    onSelectBot,
    onSelectThread,
    onNewConversation,
    onNewProject,
    onOpenView,
    onOpenProjectDetails,
    onTabChange,
    onToggleInspector,
    inspectorOpen = false,
    inspectorBadge = null,
  } = props;

  const presence = bot
    ? botPresence(bot)
    : { state: "unrecorded" as const, label: `${DEFAULT_AGENT_NAME} auto-routes`, raw: null };
  const title = conversationTitle(thread);
  const projectThreads = project
    ? threads.filter((candidate) => candidate.projectId === project.id)
    : [];

  return (
    <div
      className="border-b border-border/60 bg-card/30 shrink-0 select-none"
      data-shell="project-context"
      data-lion-pet-keepout=""
    >
      {/* ── Top row: agent identity, project chip and actions ─────────── */}
      <div className="px-4 pt-3 pb-2 flex items-center justify-between gap-4 flex-wrap">
        <BotDropdownMenu
          bots={bots}
          activeBot={bot}
          onSelectBot={onSelectBot}
          onNewConversation={() => onNewConversation(project?.id ?? null)}
          onNewProject={onNewProject || (() => onOpenView("projects"))}
          onViewConversations={() => {}}
          onViewProjects={() => onOpenView("projects")}
          onOpenSettings={() => onOpenView("bots")}
          onOpenView={onOpenView}
        >
          <div className="flex items-center gap-3 p-1 rounded-2xl hover:bg-card/80 motion-safe:transition-colors motion-reduce:transition-none cursor-pointer group">
            <div className="size-10 rounded-2xl bg-gradient-to-br from-agent-accent-1/15 to-agent-accent-2/15 text-primary border border-primary/30 flex items-center justify-center font-bold text-sm elev-1 shrink-0">
              {bot?.avatar ? (
                <span className="text-base">{bot.avatar}</span>
              ) : bot ? (
                <Code2 className="size-5 text-primary" />
              ) : (
                /* The default agent's own face, sized to sit inside the 40px
                   tile the way an emoji avatar does. Decorative - the name and
                   role sit beside it. */
                <img
                  src={DEFAULT_AGENT_AVATAR}
                  alt=""
                  className="size-10 rounded-md object-cover ring-1 ring-agent-line-subtle"
                />
              )}
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-sm text-foreground truncate">
                  {bot ? botDisplayName(bot) : DEFAULT_AGENT_NAME}
                </span>
                <ChevronDown className="size-3 text-muted-foreground group-hover:text-foreground motion-safe:transition-transform motion-reduce:transition-none" />
                <span className="inline-flex items-center gap-1 text-xs font-medium text-agent-status-online shrink-0">
                  <PresenceDot view={presence} />
                  <span className="text-xs">{presenceLabel(presence.state)}</span>
                </span>
              </div>
              <p className="text-xs text-muted-foreground truncate">
                {bot?.role || (bot ? "Autonomous Specialist" : "Orchestrator & Lead Planner")}
              </p>
            </div>
          </div>
        </BotDropdownMenu>

        {/* Project selector badge and actions */}
        <div className="flex items-center gap-2 ml-auto">
          <ProjectDropdownMenu
            project={project}
            projects={projects}
            projectThreads={projectThreads}
            activeThreadId={thread?.thread_id}
            onSwitchProject={onSwitchProject}
            onNewConversation={onNewConversation}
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

          {/* Toggle the one inspector. Always offered: the inspector holds the
              conversation, files, tasks, knowledge and agent panels even when
              no project is selected, so gating it on `project` would hide the
              only route to them. */}
          {onToggleInspector && (
            <button
              type="button"
              data-inspector-toggle=""
              onClick={onToggleInspector}
              aria-expanded={inspectorOpen}
              aria-keyshortcuts="Control+I"
              aria-label="Toggle the chat inspector"
              title="Toggle the chat inspector (Ctrl+I)"
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl border text-xs font-medium motion-safe:transition-all motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 elev-1 cursor-pointer ${
                inspectorOpen
                  ? "bg-primary text-primary-foreground border-primary elev-1"
                  : "border-border/70 bg-card/60 hover:bg-muted text-muted-foreground hover:text-foreground"
              }`}
            >
              <PanelRight className="size-3.5" />
              <span>Inspector</span>
              {inspectorBadge !== null && inspectorBadge > 0 && (
                <span className="rounded-full bg-primary/10 px-1 py-px font-mono text-xs tabular-nums text-primary">
                  {inspectorBadge}
                </span>
              )}
            </button>
          )}

          {/* New conversation */}
          <button
            type="button"
            onClick={() => onNewConversation(project?.id ?? null)}
            aria-keyshortcuts="Control+N"
            className="flex items-center gap-1 px-2.5 py-1.5 rounded-xl border border-border/70 bg-card/60 hover:bg-muted text-foreground text-xs font-medium motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 elev-1 cursor-pointer"
            title="Start new conversation (Ctrl+N)"
          >
            <Plus className="size-3.5" />
            <span>New</span>
          </button>
        </div>
      </div>

      {/* ── Breadcrumb: agent → project → conversation ─────────────────── */}
      <div className="px-4 pb-2 text-xs text-muted-foreground flex items-center gap-1.5 overflow-hidden">
        {bot ? (
          <span className="flex items-center gap-1.5 min-w-0">
            <BotGlyph initials={botInitials(bot)} avatar={bot.avatar} presence={presence} />
            <span className="text-xs font-semibold truncate max-w-32">{botDisplayName(bot)}</span>
            <PresenceLine view={presence} />
          </span>
        ) : (
          <span className="flex items-center gap-1.5 min-w-0">
            <LeadGlyph />
            <span className="text-xs font-semibold shrink-0">{DEFAULT_AGENT_NAME}</span>
            <span className="text-xs text-muted-foreground truncate min-w-0">
              auto-routes, sees every conversation
            </span>
          </span>
        )}

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        <span className="flex items-center gap-1 min-w-0">
          <FolderOpen className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {project ? (
            <span
              className="text-xs font-medium truncate max-w-40"
              title={`${project.name} — status: ${projectStatusText(project.status)}`}
            >
              {project.name}
            </span>
          ) : projectKnown ? (
            <span className="text-xs text-muted-foreground italic">No project</span>
          ) : (
            <span className="text-xs text-destructive italic">project not in the loaded list</span>
          )}
          {typeof projectThreadCount === "number" ? (
            <span className="text-xs text-muted-foreground/80">
              · {pluralCount(projectThreadCount, "chat")}
            </span>
          ) : null}
        </span>

        <ChevronRight className="size-3 shrink-0 text-muted-foreground/60" aria-hidden="true" />

        <span className="flex items-center gap-1 min-w-0">
          <MessageSquare className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
          {title ? (
            <span className="text-xs truncate max-w-56" title={title}>
              {title}
            </span>
          ) : (
            <span className="text-xs text-muted-foreground italic">New conversation</span>
          )}
        </span>
      </div>
    </div>
  );
}
