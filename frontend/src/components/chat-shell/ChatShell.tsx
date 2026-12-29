"use client";

import { type BotProfile, botDisplayName } from "@/types/bots";
import { DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import type { Project } from "@/lib/projects";
import { threadTitle } from "@/lib/threads-ext";
import { BotWorkspaceRail, type BotWorkspaceRailProps } from "./BotWorkspaceRail";
import { ChatShellLanding } from "./ChatShellLanding";
import { WorkspaceTopBar } from "./WorkspaceTopBar";
import { BotGlyph, LeadGlyph, PresenceLine } from "./Honest";
import { botPresence } from "@/lib/chat-shell";
import type { Thread } from "@/types/chat";

export type ChatShellProps = BotWorkspaceRailProps;

/**
 * The sidebar rail component: renders the left navigation hierarchy (AI Agents,
 * Current Agent, Projects, Standalone conversations, and New Project trigger).
 */
export function ChatShell(props: ChatShellProps) {
  return <BotWorkspaceRail {...props} />;
}

/**
 * The landing state, mounted into the empty message viewport.
 */
export { ChatShellLanding as ChatShellEmptyState };
export { WorkspaceTopBar };

/** The one-line "who and where" summary, for callers that want just that. */
export function ChatShellSummary(props: {
  activeBot: BotProfile | null;
  activeProjectId: string | null;
  activeThreadId: string | null;
  projects: Project[];
  threads: Thread[];
}) {
  const project = props.projects.find((candidate) => candidate.id === props.activeProjectId) ?? null;
  const thread = props.threads.find((candidate) => candidate.thread_id === props.activeThreadId) ?? null;
  const presence = props.activeBot
    ? botPresence(props.activeBot)
    : { state: "unrecorded" as const, label: `${DEFAULT_AGENT_NAME} auto-routes`, raw: null };
  return (
    <span className="inline-flex items-center gap-1.5 text-[11px] text-muted-foreground">
      {props.activeBot ? (
        <BotGlyph
          initials={props.activeBot.display_name.slice(0, 2).toUpperCase()}
          avatar={props.activeBot.avatar}
          presence={presence}
        />
      ) : (
        <LeadGlyph />
      )}
      <span className="truncate">
        {props.activeBot ? botDisplayName(props.activeBot) : DEFAULT_AGENT_NAME}
        {project ? ` in ${project.name}` : " outside any project"}
        {thread ? ` — ${threadTitle(thread)}` : " — new conversation"}
      </span>
      <PresenceLine view={presence} />
    </span>
  );
}
