/**
 * Send path: one turn from admission to archive.
 *
 * Responsibility: compose `sendMessage` - the run lock and generation, the
 * idempotent stream admission, and the frame-batched stream wiring. Thread
 * admission, swarm dispatch, the run session (folding, failure card, speech,
 * completion) and failure classification live in their own modules under
 * `chat/`. Every piece of state is owned by the shell and passed in; the hook
 * returns only the send function, so the shell keeps one copy of the
 * transcript, the selection and the run refs.
 */
import type { ChatMessage } from "@/types/chat";
import { autoTriggerCommand } from "@/lib/api";
import { apiFetch, ApiClientError } from "@/lib/api-client";
import { consumeChatStream } from "@/lib/chat-stream";
import { createFrameBatcher } from "@/lib/frame-batch";
import { appendLocalMessages } from "@/lib/history-store";
import { newIdempotencyKey, sendIdempotent } from "@/lib/idempotency";
import { cancelSpeech } from "@/lib/speech";
import { emptyTodoPlan } from "@/lib/sse-reducer";
import { touchBot } from "@/lib/bots";
import type {
  SendMessageCallOptions,
  SendMessageOptions,
  SendMessageWiring,
} from "@/components/chat/send-message-types";
import { admitDraftThread } from "@/components/chat/send-thread-admission";
import { buildRunStreamBody } from "@/components/chat/send-run-request";
import {
  applyReplaySupersede,
  createRunSession,
} from "@/components/chat/send-run-session";
import { dispatchSwarm } from "@/components/chat/send-swarm";
import { describeRunFailure } from "@/components/chat/send-failure";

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
    options: SendMessageCallOptions = {},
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

    const { threadId, admissionError: threadAdmissionError } =
      await admitDraftThread({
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
      });
    const tid = threadId;
    const replay = options.replay;
    const supersededMessages = applyReplaySupersede({
      replay,
      messages,
      setMessages,
    });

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
    const runSession = createRunSession({
      threadId: tid,
      text,
      voiceTurn,
      replay,
      supersededMessages,
      userMessage: userMsg,
      conversation: messages,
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
    });
    const { updateStream, showRequestFailure } = runSession;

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

    // The swarm branch is exclusive with the `/runs/stream` admission below:
    // the prompt is spent once, never as both a run and a swarm. A non-null
    // answer is the branch's own result (it has already cleaned up).
    const dispatched = await dispatchSwarm({
      swarmModeEnabled,
      content,
      swarmMode,
      swarmConcurrency,
      assistantId: activeBot?.name || "lead_agent",
      modelName: selectedModel,
      showRequestFailure,
      setPinnedSwarmId,
      updateLion,
      setIsLoading,
      setStreamReconnect,
      abortRef,
      runLock,
    });
    if (dispatched !== null) return dispatched;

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
            body: JSON.stringify(
              buildRunStreamBody({
                content,
                replay,
                assistantId: activeBot?.name || "lead_agent",
                selectedModel,
                planMode,
                reasoningEffort,
                delegationMode,
                subagentConcurrency,
                subagentTotal,
              }),
            ),
          },
        },
        {
          onRetry: (status) => {
            if (runIsCurrent()) setStreamReconnect(status);
          },
        },
      );

      runSession.markResponseStarted();
      updateLion("working", "I'm on it. Roaring quietly.");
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
      if (!runSession.hasAssistantContent()) {
        await showRequestFailure({ kind: "empty" });
        return false;
      }
      await runSession.finish();
    } catch (error) {
      if (await runSession.handleApprovalPause(error, controller.signal)) return false;
      await showRequestFailure(
        await describeRunFailure({
          error,
          signal: controller.signal,
          responseStarted: runSession.isResponseStarted(),
          streamedRunId: runSession.readStreamedRunId(),
          threadId: tid,
          readRunFailure,
        }),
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
    return runSession.isCompleted();
  };
  return { sendMessage };
}
