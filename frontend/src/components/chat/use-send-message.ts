/**
 * Send path: one turn from admission to archive.
 *
 * Responsibility: own `sendMessage` - the run lock and generation, thread
 * admission for a draft, swarm dispatch, the idempotent stream admission,
 * frame-batched transcript folding, voice segmenting, the failure card, and
 * the local archive writes. Every piece of state it mutates is owned by the
 * shell and passed in; the hook returns only the send function, so the shell
 * keeps its single copy of the transcript, the selection and the run refs.
 */
import type { Dispatch, SetStateAction } from "react";
import type { BotProfile } from "@/types/bots";
import type { ChatMessage, Thread, ToolCall } from "@/types/chat";
import { createThread, autoTriggerCommand } from "@/lib/api";
import { apiFetch, ApiClientError } from "@/lib/api-client";
import { suggestFollowUps } from "@/lib/assist";
import {
  chatRequestErrorMessage,
  type ChatRequestFailure,
} from "@/lib/chat-request-error";
import { chatSupportId } from "@/lib/chat-support-id";
import {
  consumeChatStream,
  StreamRunFailure,
  type StreamReconnectStatus,
} from "@/lib/chat-stream";
import { createFrameBatcher, type FrameBatcher } from "@/lib/frame-batch";
import {
  appendLocalMessages,
  remapThreadId,
  upsertLocalThread,
  type ThreadMeta,
} from "@/lib/history-store";
import { errMsg, pick, send } from "@/lib/http";
import { newIdempotencyKey, sendIdempotent } from "@/lib/idempotency";
import { DEFAULT_EFFORT, type EffortChoice } from "@/lib/reasoning-effort";
import type { PreparedReplay } from "@/lib/runs";
import {
  SpeechSegmenter,
  cancelSpeech,
  enqueueSpeech,
  isSpeechCancellation,
  waitForSpeechIdle,
} from "@/lib/speech";
import {
  emptyTodoPlan,
  type StreamMessage,
  type SubagentTask,
  type TodoPlan,
} from "@/lib/sse-reducer";
import { buildSwarmSendRequest, SWARM_RUN_ASYNC_BODY } from "@/lib/swarm-send";
import { fetchTokenUsage, type TokenUsage } from "@/lib/threads-ext";
import { confirmApprovalPause } from "@/lib/utilities";
import {
  readAutoplayEnabled,
  autoplaySpeak,
  speak,
} from "@/lib/voice";
import { touchBot } from "@/lib/bots";
import type { LionPetState } from "@/components/lion-pet";

/** The visible request failure card's data; the shell owns the state. */
export interface RequestFailureState {
  threadId: string;
  message: string;
  draft: string;
  partial: string;
  partialArchived: boolean;
  partialTools?: ToolCall[];
  approvalId?: string;
}

export interface SendMessageOptions {
  /** The open conversation, or null for a draft. */
  activeThreadId: string | null;
  /** The committed selection, read by late async answers. */
  activeThreadIdRef: { current: string | null };
  setActiveThreadId: Dispatch<SetStateAction<string | null>>;
  /** The specialist this chat runs on. */
  activeBot: BotProfile | null;
  messages: ChatMessage[];
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
  threads: Thread[];
  setThreads: Dispatch<SetStateAction<Thread[]>>;
  /** The project picked for the unsent draft. */
  pendingProjectId: string | null;
  setPendingProjectId: Dispatch<SetStateAction<string | null>>;
  /** The project/workspace pair a draft is admitted with. */
  draftProjectScope: (projectId: string | null) => {
    projectId: string | null;
    workspace: string | null;
  };
  /** The committed local thread metadata cache, keyed by thread id. */
  localThreadMetaRef: { current: Record<string, ThreadMeta> };
  /** Archive a local write and report its failure; true when it landed. */
  persistLocalHistory: (
    operation: () => Promise<void>,
    failureMessage: string,
  ) => Promise<boolean>;
  flash: (message: string) => void;
  isLoading: boolean;
  setIsLoading: Dispatch<SetStateAction<boolean>>;
  /** Synchronous run lock: two voice callbacks can arrive before a commit. */
  activeRunRef: { current: boolean };
  /** The stream in flight, so Stop and unmount can reach it. */
  abortRef: { current: AbortController | null };
  /** Bumped by navigation; a stale run archives but stops writing state. */
  runGenerationRef: { current: number };
  /** Byte-level liveness clock behind the silence notice. */
  lastByteAtRef: { current: number | null };
  /** The frame batcher of the stream in flight. */
  streamBatchRef: { current: FrameBatcher<() => void> | null };
  setInput: Dispatch<SetStateAction<string>>;
  setRequestError: (next: RequestFailureState | null) => void;
  setSuggestions: Dispatch<SetStateAction<string[]>>;
  setUsage: Dispatch<SetStateAction<TokenUsage | null>>;
  setSubagentTasks: Dispatch<SetStateAction<SubagentTask[]>>;
  setPinnedSwarmId: Dispatch<SetStateAction<string | null>>;
  setLivePlan: Dispatch<SetStateAction<TodoPlan>>;
  setStreamReconnect: (next: StreamReconnectStatus | null) => void;
  selectedModel: string;
  planMode: boolean;
  reasoningEffort: EffortChoice;
  delegationMode: string;
  subagentConcurrency: number;
  subagentTotal: number;
  swarmModeEnabled: boolean;
  swarmMode: string;
  swarmConcurrency: number;
  suggestionsOn: boolean;
  /** Drive the companion's state from the send path. */
  updateLion: (
    nextState: LionPetState,
    nextMessage?: string,
    resetAfterMs?: number,
  ) => void;
  /** Best-effort read of a failed run's own reason from the durable record. */
  readRunFailure: (threadId: string, runId: string) => Promise<string | null>;
}

/** The send path, and nothing else: the shell keeps every state owner. */
export interface SendMessageWiring {
  /**
   * Send a turn, optionally as a server-prepared replay (regenerate / edit).
   * Resolves true when the answer was committed.
   */
  sendMessage: (
    text: string,
    options?: {
      voiceTurn?: boolean;
      replay?: {
        prepared: PreparedReplay;
        supersedeIds: string[];
        appendUserMessage: boolean;
      };
    },
  ) => Promise<boolean>;
}

export function useSendMessage({
  activeThreadId,
  activeThreadIdRef,
  setActiveThreadId,
  activeBot,
  messages,
  setMessages,
  threads,
  setThreads,
  pendingProjectId,
  setPendingProjectId,
  draftProjectScope,
  localThreadMetaRef,
  persistLocalHistory,
  flash,
  isLoading,
  setIsLoading,
  activeRunRef,
  abortRef,
  runGenerationRef,
  lastByteAtRef,
  streamBatchRef,
  setInput,
  setRequestError,
  setSuggestions,
  setUsage,
  setSubagentTasks,
  setPinnedSwarmId,
  setLivePlan,
  setStreamReconnect,
  selectedModel,
  planMode,
  reasoningEffort,
  delegationMode,
  subagentConcurrency,
  subagentTotal,
  swarmModeEnabled,
  swarmMode,
  swarmConcurrency,
  suggestionsOn,
  updateLion,
  readRunFailure,
}: SendMessageOptions): SendMessageWiring {
  /** Core send: streams one answer, attaches its run id, stores everything locally. */
  /**
   * Send a turn, optionally as a **server-prepared replay**.
   *
   * `replay` is what turns "Regenerate" and "Edit & resend" from a second,
   * appended turn into the thing the buttons promise. Both used to ignore
   * their target entirely: regenerate re-sent the last user text as a *new*
   * user message (so the question appeared twice and the old answer stayed
   * above the new one), and edit discarded its `messageId` and appended the
   * replacement after the unedited turn (so the transcript showed both the
   * original and the edit, and the model still read the original — the edit
   * never reached it). The Gateway's `runs/regenerate/prepare` and
   * `runs/edit-regenerate/prepare` endpoints own the replay: they return the
   * graph input at the checkpoint *before* the turn, the checkpoint to fork
   * from, and the metadata that marks this run as a replay so the paged
   * history hides the superseded attempt.
   *
   * `supersedeIds` are the local messages the replay replaces — dropped from
   * the transcript before the turn starts. `appendUserMessage` distinguishes
   * the two callers: a regenerate re-asks the question already on screen, an
   * edit puts the replacement in its place.
   */
  const sendMessage = async (
    text: string,
    options: {
      voiceTurn?: boolean;
      replay?: {
        prepared: PreparedReplay;
        supersedeIds: string[];
        appendUserMessage: boolean;
      };
    } = {},
  ): Promise<boolean> => {
    const content = text.trim();
    // Ref is deliberately synchronous: two voice callbacks can arrive before
    // React has committed isLoading=true, and a second run must still be blocked.
    const runLock =
      typeof activeRunRef !== "undefined" ? activeRunRef : { current: false };
    const stopQueuedSpeech =
      typeof cancelSpeech === "function" ? cancelSpeech : () => undefined;
    if (!content || isLoading || runLock.current) return false;
    runLock.current = true;
    // Claim a run generation. Any user navigation bumps it, after which this
    // run still archives its own transcript but no longer writes React state.
    const runGeneration = runGenerationRef.current + 1;
    runGenerationRef.current = runGeneration;
    const runIsCurrent = () => runGenerationRef.current === runGeneration;
    // One idempotency key per logical send. The Gateway scopes it to the
    // authenticated owner and this thread, so a transport-level retry of the
    // stream admission (the only failure `sendIdempotent` retries — a server
    // answer, even a 5xx, is never re-sent) resolves to the SAME run record
    // instead of admitting a duplicate. A regenerate/replay below is a new
    // logical request and gets its own key, which is exactly right: it must
    // not resolve to the run it replaces.
    const runIdempotencyKey = newIdempotencyKey();
    const voiceTurn = options.voiceTurn === true;
    stopQueuedSpeech();
    setInput("");
    setIsLoading(true);
    setRequestError(null);
    // A new run starts from zero subagent tasks; the previous turn's receipt
    // must not be read as live work for this one.
    setSubagentTasks([]);
    // Same for the pinned swarm board: the previous dispatch's swarm is the
    // previous turn's work, and this turn has not dispatched one yet.
    setPinnedSwarmId(null);
    // Same reason: the previous turn's finished plan is not this run's plan.
    // Leaving it up would claim work is outstanding when nothing is running.
    setLivePlan(emptyTodoPlan());
    setStreamReconnect(null);
    // Fresh silence baseline: a dead byte counter from the previous turn would
    // announce a stall before this run has had a chance to speak.
    lastByteAtRef.current = Date.now();
    updateLion("thinking", "Paw-sing the request...");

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
    const tid = threadId;
    const replay = options.replay;
    // Captured before the drop so a failed replay can put them back — a failed
    // attempt supersedes nothing on the server either, and leaving the
    // transcript with the original answer removed would be a silent deletion.
    const supersededMessages =
      replay && replay.supersedeIds.length > 0
        ? messages.filter((m) => replay.supersedeIds.includes(m.id))
        : [];
    if (replay && supersededMessages.length > 0) {
      // The superseded tail leaves the transcript *before* the replacement
      // turn begins, so the transcript shows the turn that is actually
      // running. The server's own filter drops the same rows from the paged
      // history once the replay succeeds; a failed attempt restores them (see
      // `showRequestFailure`), so reloading agrees with what is on screen.
      const superseded = new Set(replay.supersedeIds);
      setMessages((prev) =>
        prev.filter((message) => !superseded.has(message.id)),
      );
    }

    // Automatically detect and trigger slash command lifecycle at the right time
    // — but never for a replay: the original turn already ran its command, and
    // re-detecting here would fire it a second time for a regenerated prompt.
    let detection: ChatMessage["autonomousDetection"];
    if (!replay) {
      try {
        const d = await autoTriggerCommand(content, undefined, true, {
          thread_id: tid,
        });
        if (d?.matched) {
          detection = d;
        }
      } catch (e) {
        console.warn("Autonomous trigger check:", e);
      }
    }

    const userMsg: ChatMessage = {
      id: `user-${Date.now()}`,
      role: "user",
      content,
      autonomousDetection: detection,
      createdAt: new Date().toISOString(),
    };
    if (!replay || replay.appendUserMessage) {
      setMessages((prev) => [...prev, userMsg]);
      await persistLocalHistory(
        () => appendLocalMessages(tid, [userMsg]),
        "Your message is visible, but its local archive write failed.",
      );
    }
    // Record bot activity on the server (last_active / version bump).
    if (activeBot) void touchBot(activeBot.name);
    setSuggestions([]);
    const controller = new AbortController();
    abortRef.current = controller;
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

    // A local draft id is not a Gateway thread. Do not append a user turn or
    // POST a run against it when server-side conversation admission failed.
    if (threadAdmissionError || threadId.startsWith("local-")) {
      const failure = threadAdmissionError;
      await showRequestFailure(
        failure instanceof ApiClientError && failure.kind === "http"
          ? { kind: "http", status: failure.status, detail: failure.detail }
          : { kind: "network" },
      );
      setIsLoading(false);
      setStreamReconnect(null);
      abortRef.current = null;
      runLock.current = false;
      return false;
    }

    // The swarm branch. `buildSwarmSendRequest` returns exactly one of the two
    // shapes, so this branch and the `/runs/stream` admission below are mutually
    // exclusive: the prompt is spent once, never as both a run and a swarm.
    const sendRequest = buildSwarmSendRequest({
      swarmModeEnabled,
      content,
      swarmMode,
      swarmConcurrency,
      assistantId: activeBot?.name || "lead_agent",
      modelName: selectedModel,
    });
    if (sendRequest.kind === "swarm") {
      try {
        const created = await send<Record<string, unknown>>("/swarms", "POST", sendRequest.create);
        const swarmId = String(pick(created, ["id", "swarm_id"], "") || "");
        if (!swarmId) {
          await showRequestFailure({ kind: "network" });
          setIsLoading(false);
          setStreamReconnect(null);
          abortRef.current = null;
          runLock.current = false;
          return false;
        }
        await send(sendRequest.runAsyncPath(swarmId), "POST", SWARM_RUN_ASYNC_BODY);
        setPinnedSwarmId(swarmId);
        updateLion("working", "Swarm dispatched. Coordinating quietly.");
        setIsLoading(false);
        setStreamReconnect(null);
        abortRef.current = null;
        runLock.current = false;
        return true;
      } catch {
        await showRequestFailure({ kind: "network" });
        setIsLoading(false);
        setStreamReconnect(null);
        abortRef.current = null;
        runLock.current = false;
        return false;
      }
    }

    try {
      // The admission POST rides an idempotency key, so a transport
      // failure (nothing was ever received) is retried with the same
      // key, path and body and resolves to this one run. A server
      // answer — success or any error status — propagates untouched:
      // the retry never re-sends a request the Gateway already decided.
      const res = await sendIdempotent(
        apiFetch,
        {
          path: `/threads/${encodeURIComponent(threadId)}/runs/stream`,
          idempotencyKey: runIdempotencyKey,
          init: {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            signal: controller.signal,
            body: JSON.stringify({
              assistant_id: activeBot?.name || "lead_agent",
              // A transient browser/network drop must not cancel durable work;
              // the explicit Stop action remains the cancellation boundary.
              on_disconnect: "continue",
              // `custom` carries the root-namespace `task_*` subagent events. Without
              // it the transcript can show only a spinner while a delegation runs.
              stream_mode: ["messages-tuple", "values", "custom"],
              ...(replay
                ? {
                    // The prepared payload is authoritative: `input` is the graph
                    // input recorded at the base checkpoint (a regenerate re-sends
                    // the original question without a second user row; an edit
                    // carries the replacement already spliced in), `checkpoint` is
                    // the fork point *before* the superseded turn, and `metadata`
                    // marks the run as a replay so the paged history hides the
                    // attempt it replaces.
                    input: replay.prepared.input,
                    checkpoint: replay.prepared.checkpoint,
                    metadata: replay.prepared.metadata,
                  }
                : { input: { messages: [{ role: "user", content }] } }),
              config: {
                configurable: {
                  model_name: selectedModel,
                  ...(planMode ? { is_plan_mode: true } : {}),
                  // `default` is omitted rather than sent as a level: it means "no
                  // explicit request", and sending the literal string would be
                  // rejected by the run boundary.
                  ...(reasoningEffort !== DEFAULT_EFFORT
                    ? { reasoning_effort: reasoningEffort }
                    : {}),
                  ...(delegationMode.startsWith("type:")
                    ? { preferred_subagent_type: delegationMode.slice("type:".length) }
                    : {}),
                  ...(delegationMode.startsWith("category:")
                    ? { preferred_subagent_category: delegationMode.slice("category:".length) }
                    : {}),
                  ...(delegationMode !== "off"
                    ? {
                        max_concurrent_subagents: subagentConcurrency,
                        max_total_subagents: subagentTotal,
                      }
                    : {}),
                },
              },
              // The delegation opt-in. `RunCreateRequest.autonomous` is the
              // server-owned switch: `start_run` applies `subagent_enabled` only
              // after ordinary client context has been sanitized, so this cannot
              // widen authorization, tool allowlists, sandbox policy, budgets or
              // ownership - it changes whether the `task` tool exists.
              //
              // Sent only when on. `false` is the default posture, and writing the
              // literal would be indistinguishable from a caller asserting it.
              ...(delegationMode !== "off" ? { autonomous: true } : {}),
            }),
          },
        },
        {
          onRetry: (status) => {
            if (runIsCurrent()) setStreamReconnect(status);
          },
        },
      );

      responseStarted = true;
      updateLion("working", "I'm on it. Roaring quietly.");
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
      // The wire emits as fast as the model produces, far faster than the
      // ~16ms a display can show. Folding every event straight into React
      // state re-renders the transcript for changes nobody can see; the
      // batcher applies every event's fold unchanged, but lets React commit
      // once per animation frame.
      const streamBatch = createFrameBatcher<() => void>((items) => {
        for (const apply of items) apply();
      });
      streamBatchRef.current = streamBatch;
      const result = await consumeChatStream(res, {
        threadId: tid,
        signal: controller.signal,
        onUpdate: (partial, runId) =>
          streamBatch.push(() => updateStream(partial, runId)),
        onTasks: (tasks) => {
          // A run that outlived its conversation must not repaint the thread
          // the user opened next.
          streamBatch.push(() => {
            if (!runIsCurrent()) return;
            setSubagentTasks(tasks);
          });
        },
        onTodos: (plan) => {
          // Same guard, same reason: a stale run's plan must not overwrite the
          // plan the current run is publishing.
          streamBatch.push(() => {
            if (!runIsCurrent()) return;
            setLivePlan(plan);
          });
        },
        onActivity: () => {
          // Same guard: a stale run's bytes must not keep a newer run's
          // silence clock looking fresh.
          if (!runIsCurrent()) return;
          lastByteAtRef.current = Date.now();
          setStreamReconnect(null);
        },
        onReconnect: (status) => {
          if (!runIsCurrent()) return;
          setStreamReconnect(status);
        },
        onEvent: (event) => {
          if (event.type === "replay-gap")
            flash(
              "Some streamed events could not be replayed. This response is incomplete.",
            );
        },
      }).finally(() => {
        // End, error and abort all leave one frame's worth of folded state in
        // the queue. Apply it before the final snapshot below so nothing the
        // stream delivered is lost or repainted out of order.
        streamBatch.flushNow();
        streamBatchRef.current = null;
      });
      updateStream(result.messages);
      if (controller.signal.aborted) {
        await showRequestFailure({ kind: "stopped" });
        return false;
      }
      if (!assistantText.trim()) {
        await showRequestFailure({ kind: "empty" });
        return false;
      }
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
            ...messages,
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
    } catch (error) {
      if (!controller.signal.aborted && error instanceof StreamRunFailure && streamedRunId) {
        try {
          const approval = await confirmApprovalPause(tid, streamedRunId);
          if (approval && !controller.signal.aborted) {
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
            return false;
          }
        } catch {
          // An unavailable or mismatched review is not evidence of a pause.
          // Preserve the ordinary incomplete-response failure below.
        }
      }
      // The run's own failure identity (stable code + correlation id) is the
      // only evidence an operator can act on, and the Gateway has always sent
      // it. `StreamRunFailure` is the one place it survives the stream layer;
      // a bare ApiClientError carries no run context, so `supportId` stays
      // undefined and the sentence renders exactly as it did before.
      const supportId =
        error instanceof StreamRunFailure
          ? chatSupportId(error.sseError)
          : null;
      // The SSE error frame carries the Gateway's reason when it sent one;
      // otherwise the durable run record is the only account of why it
      // failed. Both are untrusted text and are sanitized when rendered.
      const sseReason =
        error instanceof StreamRunFailure ? error.sseError?.message ?? null : null;
      const serverReason =
        sseReason ??
        (!controller.signal.aborted && streamedRunId
          ? await readRunFailure(tid, streamedRunId)
          : null);
      await showRequestFailure(
        controller.signal.aborted
          ? { kind: "stopped", supportId }
          : !responseStarted &&
              error instanceof ApiClientError &&
              error.kind === "http"
            ? { kind: "http", status: error.status, detail: error.detail, supportId }
            : {
                kind: responseStarted ? "stream" : "network",
                supportId,
                detail: serverReason,
              },
      );
    } finally {
      // isLoading is a workspace-wide "a run is in flight" indicator, not a
      // per-thread view. It must always clear or the composer stays wedged
      // after a run that outlived its conversation.
      setIsLoading(false);
      setStreamReconnect(null);
      abortRef.current = null;
      runLock.current = false;
      if (typeof window !== "undefined") {
        window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh"));
      }
    }
    return completed;
  };
  return { sendMessage };
}
