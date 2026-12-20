/**
 * Draft thread admission: the first real prompt commits a draft to both the
 * complete local archive and the Gateway, and a local-only thread is
 * re-admitted on Retry because it is never a valid server run target.
 *
 * Responsibility: resolve the id the run must target, remap it when the
 * Gateway assigns one, and report a server refusal without swallowing it.
 * Everything it mutates is owned by the shell and passed in.
 */
import type { Dispatch, SetStateAction } from "react";
import type { BotProfile } from "@/types/bots";
import type { Thread } from "@/types/chat";
import { createThread } from "@/lib/api";
import {
  remapThreadId,
  upsertLocalThread,
  type ThreadMeta,
} from "@/lib/history-store";
import { errMsg } from "@/lib/http";

export interface ThreadAdmissionInput {
  activeThreadId: string | null;
  threads: Thread[];
  /** The project picked for the unsent draft. */
  pendingProjectId: string | null;
  activeBot: BotProfile | null;
  /** The trimmed prompt text. */
  content: string;
  draftProjectScope: (projectId: string | null) => {
    projectId: string | null;
    workspace: string | null;
  };
  localThreadMetaRef: { current: Record<string, ThreadMeta> };
  persistLocalHistory: (
    operation: () => Promise<void>,
    failureMessage: string,
  ) => Promise<boolean>;
  flash: (message: string) => void;
  setThreads: Dispatch<SetStateAction<Thread[]>>;
  setActiveThreadId: Dispatch<SetStateAction<string | null>>;
  setPendingProjectId: Dispatch<SetStateAction<string | null>>;
}

export interface ThreadAdmission {
  /** The server id the run targets; a local id only when admission failed. */
  threadId: string;
  /** The Gateway's refusal, when the draft could not be admitted server-side. */
  admissionError: unknown;
}

export async function admitDraftThread({
  activeThreadId,
  threads,
  pendingProjectId,
  activeBot,
  content,
  draftProjectScope,
  localThreadMetaRef,
  persistLocalHistory,
  flash,
  setThreads,
  setActiveThreadId,
  setPendingProjectId,
}: ThreadAdmissionInput): Promise<ThreadAdmission> {
  let threadId = activeThreadId;
  let threadAdmissionError: unknown = null;
  if (!threadId || threadId.startsWith("local-")) {
    // The first real prompt commits the draft to both the complete local
    // archive and the Gateway. A local-only thread is also re-admitted here
    // on Retry; it is never a valid server run target.
    const localId = threadId || `local-${Date.now()}`;
    const existingDraft = threads.find((thread) => thread.thread_id === localId);
    const scope = draftProjectScope(pendingProjectId);
    const draft: Thread = existingDraft ?? {
      thread_id: localId,
      title: content.slice(0, 30),
      created_at: new Date().toISOString(),
      updated_at: new Date().toISOString(),
      botName: activeBot?.name ?? null,
      projectId: scope.projectId,
    };
    await persistLocalHistory(
      () => upsertLocalThread(draft),
      "The new chat could not be saved on this computer.",
    );
    if (!threadId) {
      setThreads((previous) => [draft, ...previous]);
      setActiveThreadId(localId);
    }
    threadId = localId;
    let serverId: string | null = null;
    try {
      serverId = await createThread(content.slice(0, 30), {
        botName: activeBot?.name ?? null,
        projectId: scope.projectId,
        workspace: scope.workspace,
      });
    } catch (error) {
      threadAdmissionError = error;
    }
    if (serverId) {
      const serverThread: Thread = { ...draft, thread_id: serverId };
      try {
        const savedMeta = await remapThreadId(localId, serverThread);
        if (savedMeta) localThreadMetaRef.current[serverId] = savedMeta;
      } catch (error) {
        flash(
          `The server chat was created, but its local id could not be remapped. ${errMsg(error)}`,
        );
      }
      setThreads((previous) =>
        previous.map((thread) =>
          thread.thread_id === localId ? serverThread : thread,
        ),
      );
      setActiveThreadId(serverId);
      setPendingProjectId(null);
      threadId = serverId;
    }
  }
  return { threadId, admissionError: threadAdmissionError };
}
