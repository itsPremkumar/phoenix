/**
 * Voice conversation lifecycle for the chat shell.
 *
 * Responsibility: everything hands-free voice mode owns - its enabled/turn
 * state, the refs the send and stop paths share, scope invalidation when the
 * operator navigates, resume-after-run, and the transcript callback that feeds
 * a spoken turn into the send path. It is one unit because these pieces only
 * make sense together: a turn is active while a run is in flight, the mode is
 * scoped to one view/thread pair, and navigation must cancel all of it.
 *
 * ChatView keeps the pane-level reset it owns (run generation, task receipts,
 * swarm board) and delegates the voice half here. The speech queue itself is
 * `lib/speech`; this module only decides when a voice turn starts, stops or
 * resumes.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { cancelSpeech } from "@/lib/speech";
import type { WorkspaceView } from "@/lib/workspace-view";

/** The send entry point a voice turn needs; ChatView's `sendMessage` fits. */
export type VoiceSendMessage = (
  text: string,
  options?: { voiceTurn?: boolean },
) => Promise<boolean>;

export interface VoiceConversationOptions {
  /** The visible section; voice only runs in `chat`. */
  view: WorkspaceView;
  /** The open conversation, or null for a blank draft. */
  activeThreadId: string | null;
  /** Whether a run is in flight, which pauses auto-resume. */
  isLoading: boolean;
  /** The in-flight stream controller, aborted when a voice turn is stopped. */
  abortRef: { current: AbortController | null };
  /** Synchronous run lock, so a voice callback cannot start a second run. */
  activeRunRef: { current: boolean };
  sendMessage: VoiceSendMessage;
  flash: (message: string) => void;
}

export interface VoiceConversation {
  enabled: boolean;
  setEnabled: Dispatch<SetStateAction<boolean>>;
  enabledRef: { current: boolean };
  turnActive: boolean;
  resumeToken: number;
  handleTranscript: (text: string) => Promise<void>;
  /** Cancel the voice half of a navigation (the caller owns run fencing). */
  stopForNavigation: () => void;
  /** End an active voice turn because the operator pressed Stop. */
  stopTurn: () => void;
}

export function useVoiceConversation({
  view,
  activeThreadId,
  isLoading,
  abortRef,
  activeRunRef,
  sendMessage,
  flash,
}: VoiceConversationOptions): VoiceConversation {
  const [enabled, setEnabled] = useState(false);
  const enabledRef = useRef(false);
  const [turnActive, setTurnActive] = useState(false);
  const [resumeToken, setResumeToken] = useState(0);
  const turnRef = useRef(false);
  const turnGenerationRef = useRef(0);
  const resumePendingRef = useRef(false);
  const scopeRef = useRef<string | null>(null);
  const viewRef = useRef(view);

  useEffect(() => {
    enabledRef.current = enabled;
  }, [enabled]);

  const resetTurn = useCallback(
    ({
      abort,
      disable,
      clearTurnActive,
      cancel,
    }: {
      abort: boolean;
      disable: boolean;
      clearTurnActive: boolean;
      cancel: boolean;
    }) => {
      if (abort && turnRef.current) abortRef.current?.abort();
      turnGenerationRef.current += 1;
      turnRef.current = false;
      resumePendingRef.current = false;
      if (disable) {
        enabledRef.current = false;
        setEnabled(false);
      }
      if (clearTurnActive) setTurnActive(false);
      if (cancel) cancelSpeech();
    },
    [abortRef],
  );

  // Voice is scoped to this ChatView/thread. A local thread id can be remapped
  // to its server id during the first voice turn, so that transition is kept;
  // explicit navigation paths also stop the mode below.
  useEffect(() => {
    viewRef.current = view;
    const nextScope = `${view}:${activeThreadId || "new"}`;
    const previousScope = scopeRef.current;
    if (previousScope !== null && previousScope !== nextScope) {
      const previousView = previousScope.split(":", 1)[0];
      const nextView = nextScope.split(":", 1)[0];
      const localThreadRemap =
        turnRef.current && previousView === "chat" && nextView === "chat";
      if (!localThreadRemap) {
        resetTurn({ abort: true, disable: true, clearTurnActive: false, cancel: true });
      }
    }
    scopeRef.current = nextScope;
  }, [view, activeThreadId, resetTurn]);

  // A voice turn that ended while a run was still in flight resumes once the
  // run settles, so the conversation loop continues without a second run.
  useEffect(() => {
    if (isLoading || !resumePendingRef.current) return;
    resumePendingRef.current = false;
    setResumeToken((token) => token + 1);
  }, [isLoading]);

  useEffect(
    () => () => {
      if (turnRef.current) abortRef.current?.abort();
      turnGenerationRef.current += 1;
      turnRef.current = false;
      resumePendingRef.current = false;
      cancelSpeech();
    },
    [abortRef],
  );

  const handleTranscript = async (text: string) => {
    const content = text.trim();
    if (!content || !enabledRef.current || viewRef.current !== "chat") return;
    if (activeRunRef.current) {
      // A final endpoint can race a manual run. Keep the session alive without
      // creating a second run; the normal run guard remains authoritative.
      resumePendingRef.current = true;
      return;
    }
    if (turnRef.current) return;
    const generation = turnGenerationRef.current;
    turnRef.current = true;
    setTurnActive(true);
    try {
      await sendMessage(content, { voiceTurn: true });
    } catch (error) {
      flash(
        `Voice turn failed: ${error instanceof Error ? error.message : String(error)}`,
      );
    } finally {
      turnRef.current = false;
      if (generation === turnGenerationRef.current) {
        setTurnActive(false);
        // A navigation/stop during the run owns the outcome; do not resume into
        // a different thread or resurrect a user-disabled conversation.
        if (enabledRef.current && viewRef.current === "chat") {
          setResumeToken((token) => token + 1);
        }
      }
    }
  };

  const stopForNavigation = () => {
    resetTurn({ abort: true, disable: true, clearTurnActive: true, cancel: true });
  };

  const stopTurn = () => {
    if (!turnRef.current) return;
    resetTurn({ abort: false, disable: true, clearTurnActive: true, cancel: false });
  };

  return {
    enabled,
    setEnabled,
    enabledRef,
    turnActive,
    resumeToken,
    handleTranscript,
    stopForNavigation,
    stopTurn,
  };
}
