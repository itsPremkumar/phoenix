/**
 * One admitted run's session: the mutable state a single send accumulates
 * while its stream is consumed, and the operations that read or publish it.
 *
 * Responsibility: fold stream updates into the transcript, report a request
 * failure honestly (including whether the partial answer reached the local
 * archive), drive voice segmenting, and run the completion effects in the
 * order the answer commits. Admission and control flow stay in the send path;
 * this session owns what one admitted run knows about itself. Every binding it
 * mutates is owned by the shell and passed in.
 */
import type { Dispatch, SetStateAction } from "react";
import type { ChatMessage } from "@/types/chat";
import { suggestFollowUps } from "@/lib/assist";
import {
  chatRequestErrorMessage,
  type ChatRequestFailure,
} from "@/lib/chat-request-error";
import { StreamRunFailure } from "@/lib/chat-stream";
import { appendLocalMessages } from "@/lib/history-store";
import {
  SpeechSegmenter,
  enqueueSpeech,
  isSpeechCancellation,
  waitForSpeechIdle,
} from "@/lib/speech";
import type { StreamMessage } from "@/lib/sse-reducer";
import { fetchTokenUsage, type TokenUsage } from "@/lib/threads-ext";
import { confirmApprovalPause } from "@/lib/utilities";
import { readAutoplayEnabled, autoplaySpeak, speak } from "@/lib/voice";
import type { LionPetState } from "@/components/lion-pet";
import type {
  RequestFailureState,
  SendReplayOptions,
} from "@/components/chat/send-message-types";

export interface RunSessionInput {
  /** The server thread this run targets. */
  threadId: string;
  /** The raw draft text, restored to the composer on failure. */
  text: string;
  voiceTurn: boolean;
  replay: SendReplayOptions | undefined;
  /** The messages the replay replaces, captured before they were dropped. */
  supersededMessages: ChatMessage[];
  /** The user row this send appended (or would have appended). */
  userMessage: ChatMessage;
  /** The transcript as it stood when the send began (for follow-ups). */
  conversation: ChatMessage[];
  suggestionsOn: boolean;
  runIsCurrent: () => boolean;
  activeThreadIdRef: { current: string | null };
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
  setRequestError: (next: RequestFailureState | null) => void;
  setInput: Dispatch<SetStateAction<string>>;
  setSuggestions: Dispatch<SetStateAction<string[]>>;
  setUsage: Dispatch<SetStateAction<TokenUsage | null>>;
  persistLocalHistory: (
    operation: () => Promise<void>,
    failureMessage: string,
  ) => Promise<boolean>;
  flash: (message: string) => void;
  updateLion: (
    nextState: LionPetState,
    nextMessage?: string,
    resetAfterMs?: number,
  ) => void;
}

export interface RunSession {
  /** Fold one stream snapshot into the transcript (and voice segments). */
  updateStream: (partial: StreamMessage[], runId?: string) => void;
  /** Archive what arrived, then paint the retry card (unless navigated away). */
  showRequestFailure: (failure: ChatRequestFailure) => Promise<void>;
  /**
   * Handle an approval pause: archive the pending call and show its review
   * card. Resolves true when the run is paused (the send path stops there).
   */
  handleApprovalPause: (error: unknown, signal: AbortSignal) => Promise<boolean>;
  /** Whether any answer text was folded (the empty-answer check). */
  hasAssistantContent: () => boolean;
  /** The admission POST succeeded; later failures are stream failures. */
  markResponseStarted: () => void;
  isResponseStarted: () => boolean;
  readStreamedRunId: () => string | undefined;
  /** The post-stream effects: speech, success paint, usage, archive, suggestions. */
  finish: () => Promise<void>;
  /** Whether the answer was committed before the optional effects ran. */
  isCompleted: () => boolean;
}

export interface ReplaySupersedeInput {
  replay: SendReplayOptions | undefined;
  messages: ChatMessage[];
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
}

/**
 * Drop the replay's superseded tail from the transcript and return it.
 *
 * The tail leaves *before* the replacement turn begins, so the transcript
 * shows the turn that is actually running. The server's own filter drops the
 * same rows from the paged history once the replay succeeds; the return value
 * lets a failed attempt restore them (see `showRequestFailure`), so reloading
 * agrees with what is on screen.
 */
export function applyReplaySupersede({
  replay,
  messages,
  setMessages,
}: ReplaySupersedeInput): ChatMessage[] {
  // Captured before the drop so a failed replay can put them back — a failed
  // attempt supersedes nothing on the server either, and leaving the
  // transcript with the original answer removed would be a silent deletion.
  const supersededMessages =
    replay && replay.supersedeIds.length > 0
      ? messages.filter((m) => replay.supersedeIds.includes(m.id))
      : [];
  if (replay && supersededMessages.length > 0) {
    const superseded = new Set(replay.supersedeIds);
    setMessages((prev) =>
      prev.filter((message) => !superseded.has(message.id)),
    );
  }
  return supersededMessages;
}

export function createRunSession({
  threadId,
  text,
  voiceTurn,
  replay,
  supersededMessages,
  userMessage,
  conversation,
  suggestionsOn,
  runIsCurrent,
  activeThreadIdRef,
  setMessages,
  setRequestError,
  setInput,
  setSuggestions,
  setUsage,
  persistLocalHistory,
  flash,
  updateLion,
}: RunSessionInput): RunSession {
  const tid = threadId;
  const userMsg = userMessage;
  const assistantMsgId = `asst-${Date.now()}`;
  const assistantCreatedAt = new Date().toISOString();
  let assistantText = "";
  let responseStarted = false;
  let streamedRunId: string | undefined;
  let deliveredMessages: ChatMessage[] = [];
  let completed = false;
  const streamedIds = new Set<string>();
  const speechSegmenter = voiceTurn ? new SpeechSegmenter() : null;
  let speechFailureShown = false;
  const enqueueVoiceSegment = (segment: string) => {
    const value = segment.trim();
    if (!value) return;
    void enqueueSpeech(value, {
      player: (valueToSpeak, signal) => speak(valueToSpeak, { signal }),
    }).catch((error: unknown) => {
      if (!isSpeechCancellation(error) && !speechFailureShown) {
        speechFailureShown = true;
        flash(
          `Voice speech failed: ${error instanceof Error ? error.message : String(error)}`,
        );
      }
    });
  };
  const showRequestFailure = async (failure: ChatRequestFailure) => {
    let partialArchived = false;
    const hasPartialContent =
      responseStarted &&
      (assistantText.trim() !== "" ||
        deliveredMessages.some(
          (message) =>
            Array.isArray(message.toolCalls) && message.toolCalls.length > 0,
        ));
    if (hasPartialContent) {
      // The partial transcript is archived even when the user has already
      // navigated away — the local copy must not depend on the UI state.
      partialArchived = await persistLocalHistory(
        () => appendLocalMessages(tid, deliveredMessages),
        "The incomplete response could not be added to the local archive.",
      );
    }
    // After a navigation the visible thread is a different conversation, so
    // the transcript/composer side effects below must not be painted under it.
    if (!runIsCurrent()) return;
    setMessages((prev) => {
      const kept = prev.filter((message) => !streamedIds.has(message.id));
      if (supersededMessages.length === 0) return kept;
      // A replay that did not complete supersedes nothing: put its original
      // turn back, and drop the replacement row this call appended (its text
      // is in the retry panel, which is where the user can act on it).
      const appendedId = replay?.appendUserMessage ? userMsg.id : null;
      return [
        ...kept.filter((message) => message.id !== appendedId),
        ...supersededMessages,
      ];
    });
    setRequestError({
      threadId: tid,
      message: chatRequestErrorMessage({ ...failure, partialArchived }),
      draft: text,
      partial: assistantText,
      partialArchived,
      partialTools: deliveredMessages.flatMap((message) => message.toolCalls ?? []),
    });
    setInput((current) => current || text);
    if (failure.kind === "stopped") {
      updateLion(
        "idle",
        "Stopping safely. The workspace is ready whenever you are.",
      );
    } else {
      updateLion(
        "error",
        "That path needs another look. I kept the draft safe.",
      );
    }
  };
  let lastMidStreamRefresh = 0;
  const updateStream = (partial: StreamMessage[], runId?: string) => {
    if (runId) streamedRunId = runId;
    deliveredMessages = partial.map((message) => ({
      id: message.runId
        ? JSON.stringify([message.runId, message.id])
        : assistantMsgId,
      role: "assistant",
      content: message.content,
      thinking: message.thinking,
      toolCalls: message.toolCalls,
      createdAt: assistantCreatedAt,
      runId: message.runId || undefined,
    }));
    assistantText = deliveredMessages
      .map((message) => message.content)
      .join("\n\n");
    if (speechSegmenter) {
      for (const segment of speechSegmenter.pushSnapshot(assistantText))
        enqueueVoiceSegment(segment);
    }
    for (const message of deliveredMessages) streamedIds.add(message.id);
    const hasSettledTool = deliveredMessages.some((m) =>
      m.toolCalls?.some((tc) => tc.status !== undefined && tc.status !== "running"),
    );
    if (hasSettledTool && typeof window !== "undefined") {
      const now = Date.now();
      if (now - lastMidStreamRefresh > 1500) {
        lastMidStreamRefresh = now;
        window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
      }
    }
    // A run that outlived its conversation must not repaint the thread the
    // user opened next; the transcript is still archived below.
    if (!runIsCurrent()) return;
    setMessages((prev) => [
      ...prev.filter((message) => !streamedIds.has(message.id)),
      ...deliveredMessages,
    ]);
  };
  /**
   * Archive a pending approval whose run is paused, and show its review card.
   *
   * The whole block, archive included, is protected: an unavailable or
   * mismatched review is not evidence of a pause, so a throw falls back to the
   * ordinary incomplete-response failure instead of a half-painted card.
   */
  const handleApprovalPause = async (
    error: unknown,
    signal: AbortSignal,
  ): Promise<boolean> => {
    if (!signal.aborted && error instanceof StreamRunFailure && streamedRunId) {
      try {
        const approval = await confirmApprovalPause(tid, streamedRunId);
        if (approval && !signal.aborted) {
          const partialArchived = await persistLocalHistory(
            () => appendLocalMessages(tid, deliveredMessages),
            "The pending tool call could not be added to the local archive.",
          );
          if (runIsCurrent()) {
            // The request was admitted and is waiting for a decision, not a
            // failed submission to replay. Keep its measured calls visible.
            setMessages((prev) => [
              ...prev.filter((message) => !streamedIds.has(message.id)),
              ...deliveredMessages,
            ]);
            setRequestError({ threadId: tid, approvalId: approval.id,
              message: approval.state === "pending"
                ? "This run is waiting for an operator decision. Review this exact call in Utilities → Approvals."
                : "The tool decision is recorded. This run is waiting for explicit continuation in Utilities → Approvals.",
              draft: text, partial: "", partialArchived });
            updateLion("idle", "This call is waiting for review or continuation. It has not been executed.");
          }
          return true;
        }
      } catch {
        // An unavailable or mismatched review is not evidence of a pause.
        // Preserve the ordinary incomplete-response failure below.
      }
    }
    return false;
  };
  const finish = async () => {
    if (speechSegmenter) {
      for (const segment of speechSegmenter.flush())
        enqueueVoiceSegment(segment);
    }
    // The answer is committed before optional speech playback. Stopping
    // playback must not erase a response that already streamed successfully.
    completed = true;
    if (runIsCurrent())
      updateLion("success", "Task complete. Nice work, team.", 4200);
    // A run that finished only after its thread was re-opened is still the
    // answer for that thread: paint it now instead of leaving an empty run.
    if (!runIsCurrent() && activeThreadIdRef.current === tid) {
      setMessages((prev) => [
        ...prev.filter((message) => !streamedIds.has(message.id)),
        ...deliveredMessages,
      ]);
      updateLion("success", "Task complete. Nice work, team.", 4200);
    }
    try {
      const usage = await fetchTokenUsage(threadId);
      if (runIsCurrent() || activeThreadIdRef.current === tid) setUsage(usage);
    } catch {}

    await persistLocalHistory(
      () => appendLocalMessages(tid, deliveredMessages),
      "The response completed, but its local archive write failed.",
    );

    if (speechSegmenter) {
      // Keep capture paused until every already-queued local TTS segment has
      // finished (or was cancelled by Stop). This prevents self-hearing.
      await waitForSpeechIdle();
    }
    // Full-response autoplay remains the manual-text behavior. Voice turns
    // already streamed their sentence segments above and must not overlap a
    // second full-response request.
    if (!voiceTurn && readAutoplayEnabled()) {
      void autoplaySpeak(assistantText, {
        onFailure: (message) => flash(`Autoplay failed: ${message}`),
      });
    }

    // Follow-up suggestions.
    if (suggestionsOn) {
      try {
        const convo = [
          ...conversation,
          userMsg,
          {
            ...userMsg,
            id: assistantMsgId,
            role: "assistant" as const,
            content: assistantText,
          },
        ]
          .slice(-6)
          .map((m) => ({ role: m.role, content: m.content.slice(0, 2000) }));
        const s = await suggestFollowUps(threadId, convo);
        if (runIsCurrent()) setSuggestions(s);
      } catch {
        /* suggestions are optional */
      }
    }
  };
  return {
    updateStream,
    showRequestFailure,
    handleApprovalPause,
    hasAssistantContent: () => assistantText.trim() !== "",
    markResponseStarted: () => {
      responseStarted = true;
    },
    isResponseStarted: () => responseStarted,
    readStreamedRunId: () => streamedRunId,
    finish,
    isCompleted: () => completed,
  };
}
