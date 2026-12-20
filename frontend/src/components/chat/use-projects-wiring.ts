/**
 * Project scope wiring: the active project, its workspace folder and the
 * scope an unsent draft is admitted with.
 *
 * Responsibility: resolve which project the active conversation belongs to
 * (server metadata first, pending pick fallback), the folder that scopes it,
 * and the project/workspace pair a new draft carries. Project ownership is
 * durable only through the project folder, so a project without one yields no
 * scope at all and a draft never claims it.
 */
import { useMemo, useRef } from "react";
import type { Thread } from "@/types/chat";
import { projectWorkspaceFolder, type Project } from "@/lib/projects";

export interface ProjectsWiringOptions {
  /** The loaded project list. */
  projects: Project[];
  /** Every known conversation row. */
  threads: Thread[];
  /** The conversation on screen, or null for a fresh draft. */
  activeThreadId: string | null;
  /** The project picked for an unsent draft, before it has a thread. */
  pendingProjectId: string | null;
}

export interface ProjectsWiring {
  /** Project owning the active thread (server field first, pending pick fallback). */
  activeProjectId: string | null;
  /** The active project's row, or null when the loaded list does not hold it. */
  activeProject: Project | null;
  /** The project scope a new conversation is admitted with. */
  draftProjectScope: (projectId: string | null) => {
    projectId: string | null;
    workspace: string | null;
  };
  /** Generation of the current blank draft: a late repair must not scope a later one. */
  draftScopeGenerationRef: { current: number };
}

export function useProjectsWiring({
  projects,
  threads,
  activeThreadId,
  pendingProjectId,
}: ProjectsWiringOptions): ProjectsWiring {
  /** Project owning the active thread (server field first, pending pick fallback). */
  const activeProjectId: string | null =
    threads.find((t) => t.thread_id === activeThreadId)?.projectId ||
    pendingProjectId;

  const activeProject = useMemo(
    () => projects.find((p) => p.id === activeProjectId) ?? null,
    [projects, activeProjectId],
  );

  /**
   * The workspace a project scopes its conversations to.
   *
   * Project ownership is durable only through the project folder: the thread's
   * `workspace` carries it on the server, and it doubles as the agent's
   * filesystem jail.
   */
  const projectWorkspace = (projectId: string | null): string | null =>
    projectId
      ? projectWorkspaceFolder(projects.find((project) => project.id === projectId))
      : null;

  /**
   * The project scope a new conversation is admitted with.
   *
   * Both fields travel to the server: `workspace` is the durable association
   * (and the agent's jail), `projectId` is the advisory metadata. A project
   * without a folder yields no scope at all, so a draft never claims it.
   */
  const draftProjectScope = (
    projectId: string | null,
  ): { projectId: string | null; workspace: string | null } => {
    const workspace = projectWorkspace(projectId);
    return { projectId: workspace ? projectId : null, workspace };
  };

  /** Generation of the current blank draft: a late folder repair must not scope a later one. */
  const draftScopeGenerationRef = useRef(0);
  return {
    activeProjectId,
    activeProject,
    draftProjectScope,
    draftScopeGenerationRef,
  };
}