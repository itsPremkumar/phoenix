/**
 * Draft scope: what an unsent conversation is attached to.
 *
 * Responsibility: own the project-scope handlers for the composer and the
 * sidebar - repairing a folder-less project's workspace, moving a persisted
 * thread into (or out of) a project, and starting a blank New Chat draft that
 * keeps its chosen project without admitting a thread. A generation ref guards
 * every async answer, so a late repair cannot scope a draft the operator has
 * already moved on from.
 */
import type { Dispatch, SetStateAction } from "react";
import type { ChatMessage, Thread } from "@/types/chat";
import type { ThreadGoal, TokenUsage } from "@/lib/threads-ext";
import {
  ensureProjectFolder,
  projectWorkspaceFolder,
  type Project,
} from "@/lib/projects";
import { moveThread } from "@/lib/threads-ext";
import { errMsg } from "@/lib/http";
import type { WorkspaceView } from "@/lib/workspace-view";

/** Reset the composer/thread state to a blank draft (no thread, no messages). */
export function clearDraftChatState(opts: {
  setPendingProjectId: Dispatch<SetStateAction<string | null>>;
  setActiveThreadId: Dispatch<SetStateAction<string | null>>;
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
  setGoalText: Dispatch<SetStateAction<string | null>>;
  setGoalDetails: Dispatch<SetStateAction<ThreadGoal | null>>;
  setGoalReadError: Dispatch<SetStateAction<string | null>>;
  setUsage: Dispatch<SetStateAction<TokenUsage | null>>;
  setSuggestions: Dispatch<SetStateAction<string[]>>;
  setRequestError: (next: null) => void;
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
}): void {
  opts.setPendingProjectId(null);
  opts.setActiveThreadId(null);
  opts.setMessages([]);
  opts.setGoalText(null);
  opts.setGoalDetails(null);
  opts.setGoalReadError(null);
  opts.setUsage(null);
  opts.setSuggestions([]);
  opts.setRequestError(null);
  opts.setView("chat");
}

export interface DraftScopeOptions {
  /** The open conversation, or null for an unsent draft. */
  activeThreadId: string | null;
  /** The committed selection, read by late async answers. */
  activeThreadIdRef: { current: string | null };
  setActiveThreadId: Dispatch<SetStateAction<string | null>>;
  /** The conversation list, kept in step with a confirmed project move. */
  setThreads: Dispatch<SetStateAction<Thread[]>>;
  /** The project list the scope chip resolves against. */
  projects: Project[];
  setProjects: Dispatch<SetStateAction<Project[]>>;
  setPendingProjectId: Dispatch<SetStateAction<string | null>>;
  /** Bumped by every user-initiated scope change; stale answers are dropped. */
  draftScopeGenerationRef: { current: number };
  /** Bumped by New Chat so an in-flight history read stops applying. */
  historyLoadGenerationRef: { current: number };
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
  setGoalText: Dispatch<SetStateAction<string | null>>;
  setGoalDetails: Dispatch<SetStateAction<ThreadGoal | null>>;
  setGoalReadError: Dispatch<SetStateAction<string | null>>;
  setUsage: Dispatch<SetStateAction<TokenUsage | null>>;
  setSuggestions: Dispatch<SetStateAction<string[]>>;
  /** Clears the visible request error; the moved code only ever clears it. */
  setRequestError: (next: null) => void;
  setView: (
    next: WorkspaceView,
    explicit?: Readonly<Record<string, string>>,
  ) => void;
  flash: (message: string) => void;
  /** Invalidate an in-flight run and stop voice before navigating. */
  stopVoiceForNavigation: () => void;
}

/** The draft-scope handlers the shell renders. */
export interface DraftScope {
  /** Start a blank draft, scoped to `projectId` when one is given. */
  handleNewChat: (projectId?: string | null) => void;
  /** Scope the unsent draft, or move the persisted thread, to `projectId`. */
  handlePickProject: (projectId: string | null) => Promise<void>;
}

export function useDraftScope({
  activeThreadId,
  activeThreadIdRef,
  setActiveThreadId,
  setThreads,
  projects,
  setProjects,
  setPendingProjectId,
  draftScopeGenerationRef,
  historyLoadGenerationRef,
  setMessages,
  setGoalText,
  setGoalDetails,
  setGoalReadError,
  setUsage,
  setSuggestions,
  setRequestError,
  setView,
  flash,
  stopVoiceForNavigation,
}: DraftScopeOptions): DraftScope {
  /**
   * Give a folder-less project a usable workspace instead of refusing.
   *
   * D-26 keeps a project without a folder from owning a conversation, because
   * the thread's workspace (the project folder) is the durable association and
   * the agent's jail. Rather than dead-ending the operator, ask the server for
   * the project's default folder under the configured workspace root (one
   * PATCH), keep the loaded project list in step, and return the usable folder.
   * `null` means the repair failed; the reason is flashed, never swallowed.
   */
  const ensureProjectWorkspace = async (projectId: string): Promise<string | null> => {
    const project = projects.find((row) => row.id === projectId);
    const existing = projectWorkspaceFolder(project);
    if (existing) return existing;
    try {
      const updated = await ensureProjectFolder(projectId);
      setProjects((previous) => previous.map((row) => (row.id === updated.id ? updated : row)));
      const folder = projectWorkspaceFolder(updated);
      if (!folder) throw new Error("The server answered without a project folder.");
      flash(`“${updated.name}” had no project folder, so its default workspace was set to ${folder}.`);
      return folder;
    } catch (error) {
      flash(
        `“${project?.name ?? projectId}” has no project folder and no default workspace could be created. ${errMsg(error)}`,
      );
      return null;
    }
  };

  /**
   * Scope an unsent draft now, or move the current persisted thread.
   *
   * A project without a folder is repaired first - its default workspace is
   * created under the configured workspace root - instead of the chip flipping
   * back to "Standalone Chat • No project".
   */
  const handlePickProject = async (projectId: string | null) => {
    const generation = ++draftScopeGenerationRef.current;
    if (!activeThreadId || activeThreadId.startsWith("local-")) {
      if (!projectId) {
        setPendingProjectId(null);
        flash("Project scope cleared.");
        return;
      }
      const workspace = await ensureProjectWorkspace(projectId);
      // The operator may have picked another project while the repair ran.
      if (draftScopeGenerationRef.current !== generation) return;
      setPendingProjectId(workspace ? projectId : null);
      if (workspace) flash("This new conversation will open in the selected project.");
      return;
    }
    try {
      // The move route refuses a project with no folder, so repair it first.
      if (projectId && !(await ensureProjectWorkspace(projectId))) return;
      // The server persists the association (the project folder on the thread);
      // only a confirmed move may update the chip, or "1 chats" is a lie.
      await moveThread(activeThreadId, projectId);
      setPendingProjectId(null);
      setThreads((previous) =>
        previous.map((thread) =>
          thread.thread_id === activeThreadId
            ? { ...thread, projectId }
            : thread,
        ),
      );
      flash(
        projectId ? "Chat moved into project." : "Chat removed from project.",
      );
    } catch (error) {
      flash(`Couldn't move this chat. ${errMsg(error)}`);
    }
  };

  const handleNewChat = (projectId: string | null = null) => {
    stopVoiceForNavigation();
    // Invalidate old history immediately, including when this explicit new
    // draft is already null and React has no thread-change effect to run.
    historyLoadGenerationRef.current += 1;
    const generation = ++draftScopeGenerationRef.current;
    // A blank composer is an unsent draft, not history. Do not create a local
    // or server thread until the first real message/file/command exists.
    // Keep its selected project on the draft itself; calling handlePickProject
    // here would still see the previous render's activeThreadId and move the
    // old conversation instead of scoping this new one.
    clearDraftChatState({
      setPendingProjectId,
      setActiveThreadId,
      setMessages,
      setGoalText,
      setGoalDetails,
      setGoalReadError,
      setUsage,
      setSuggestions,
      setRequestError,
      setView,
    });
    if (!projectId) return;
    const project = projects.find((row) => row.id === projectId);
    const workspace = projectWorkspaceFolder(project);
    if (workspace) {
      setPendingProjectId(projectId);
      return;
    }
    // A folder-less project is repaired instead of refused: the server sets
    // its default workspace, then this still-blank draft is scoped to it. A
    // late answer is dropped when the operator has moved on (sent the draft,
    // opened another chat, picked another project).
    void ensureProjectFolder(projectId)
      .then((updated) => {
        setProjects((previous) => previous.map((row) => (row.id === updated.id ? updated : row)));
        if (draftScopeGenerationRef.current !== generation || activeThreadIdRef.current !== null) return;
        if (!projectWorkspaceFolder(updated)) return;
        setPendingProjectId(updated.id);
        flash(`“${updated.name}” got its default project folder, so this conversation is scoped to it.`);
      })
      .catch((error) => {
        flash(
          `“${project?.name ?? projectId}” has no project folder and no default workspace could be created. ${errMsg(error)}`,
        );
      });
  };
  return { handleNewChat, handlePickProject };
}
