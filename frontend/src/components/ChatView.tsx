"use client";

import {
  useState,
  useEffect,
  useMemo,
  useRef,
  useCallback,
  Suspense,
} from "react";
// `next/dynamic`, not `React.lazy`: a lazy section cannot be server-rendered, so the
// server shipped the Suspense fallback and React discarded the whole server tree on
// hydration (error #418 on every non-chat view). `dynamic` participates in the App
// Router module graph and renders the real section on the server.
import dynamic from "@/lib/dynamic";
import { ThreadSidebar } from "@/components/ThreadSidebar";
import { MessageItem } from "@/components/MessageItem";
import { ConversationGoalPanel } from "@/components/ConversationGoalPanel";
import { ActivityStatus } from "@/components/ActivityStatus";
import { NetworkWaitBubbles } from "@/components/NetworkWaitBubbles";
import { SubagentList } from "@/components/SubagentList";
import { SwarmBoard } from "@/components/agent-ui/SwarmBoard";
import { DelegationGraph } from "@/components/agent-ui/DelegationGraph";
import { AgentToolBlocks } from "@/components/agent-ui/AgentToolBlocks";
import { hasDelegationNesting } from "@/lib/delegation-graph";
import { ThreadBatchRunBoard } from "@/components/ThreadBatchRunBoard";
import { TranscriptSearch } from "@/components/TranscriptSearch";
import { findTranscriptMatches, toSearchable } from "@/lib/transcript-search";
import { DEFAULT_DELEGATION_MODE } from "@/lib/delegation-preference";
import {
  cancelQueuedSend,
  emptyQueuedSends,
  enqueueQueuedSend,
  takeNextQueuedSend,
  type QueuedSendState,
} from "@/components/chat/composer/queued-send";
import { readServerPreference, writeServerPreference } from "@/lib/preferences";
import { buildSwarmSendRequest, SWARM_RUN_ASYNC_BODY } from "@/lib/swarm-send";
import { exportTranscript, exportFilename } from "@/lib/transcript-export";
import {
  earlierLabel,
  ensureIndexVisible,
  initialStart,
  nextWindowState,
  revealEarlier,
  type TranscriptWindowState,
} from "@/lib/transcript-window";
import { collectWorkspaceContent } from "@/lib/workspace-sheet";
import { TaskList } from "@/components/TaskList";
import type { SubagentTask } from "@/lib/sse-reducer";
import { emptyTodoPlan, type TodoPlan } from "@/lib/sse-reducer";
import { currentTurn, deriveActivity, silenceNotice } from "@/lib/activity";

import { useSwarmPreferenceSync } from "@/components/SwarmModeControl";
import { AppRail, CommandPaletteHost } from "@/components/shell";
import { WorkspaceVitals } from "@/components/WorkspaceVitals";
import {
  workspaceViewFromSearch,
  workspaceViewUrlFor,
  type WorkspaceView,
} from "@/lib/workspace-view";
import type { ChatMessage, Thread, AIModel } from "@/types/chat";
import type { ToolCall } from "@/types/chat";
import type { BotProfile } from "@/types/bots";
import {
  fetchThreadsResult,
  createThread,
  fetchThreadHistoryResult,
  fetchAvailableModels,
  fetchModelCatalog,
  autoTriggerCommand,
} from "@/lib/api";
import { apiFetch, ApiClientError } from "@/lib/api-client";
import {
  DEFAULT_EFFORT,
  FALLBACK_LABELS,
  FALLBACK_LADDER,
  reconcileEffortForModel,
  type EffortChoice,
} from "@/lib/reasoning-effort";
import { consumeChatStream, StreamRunFailure } from "@/lib/chat-stream";
import { createFrameBatcher, type FrameBatcher } from "@/lib/frame-batch";
import { newIdempotencyKey, sendIdempotent } from "@/lib/idempotency";
import type { StreamMessage } from "@/lib/sse-reducer";
import {
  chatRequestErrorMessage,
  type ChatRequestFailure,
} from "@/lib/chat-request-error";
import { chatSupportId } from "@/lib/chat-support-id";
import { confirmApprovalPause } from "@/lib/utilities";
import { branding } from "@/lib/branding";

import { initialSelectedModel } from "@/lib/model-menu";
import { freeCatalogHeadline } from "@/lib/freeCatalogView";
import { currentOperatorIdentity, subscribeOperatorName } from "@/lib/operator";
import { LION_PET_ENABLED, LionPet, useLionPetActivity } from "@/components/lion-pet";
import { fetchBotsResult, touchBot } from "@/lib/bots";
import type { MentionAgent } from "@/lib/agent-mentions";
import { fetchFeatures, fetchOpsStatus, type FeatureFlags } from "@/lib/workspace";
import {
  listThreadRuns,
  cancelRun,
  fetchRun,
  prepareRegenerate,
  prepareEditRegenerate,
} from "@/lib/runs";
import {
  createThreadReads,
  httpStatusOf,
  isUnusableThreadStatus,
  ThreadGoneError,
} from "@/lib/thread-reads";
import { rateMessage } from "@/lib/feedback";
import {
  suggestionsEnabled,
  suggestFollowUps,
  polishDraft,
} from "@/lib/assist";
import { listCommands, executeCommand, type SlashCommand } from "@/lib/commands";
import { readAutoplayEnabled, autoplaySpeak, speak } from "@/lib/voice";
import {
  SpeechSegmenter,
  cancelSpeech,
  enqueueSpeech,
  isSpeechCancellation,
  waitForSpeechIdle,
} from "@/lib/speech";
import {
  loadStore,
  upsertLocalThread,
  remapThreadId,
  appendLocalMessages,
  setLocalMessages,
  updateLocalMessage,
  removeLocalThread,
  setThreadMeta,
  exportStoreJson,
  importStoreJson,
  type ThreadMeta,
} from "@/lib/history-store";
import { uploadFiles } from "@/lib/files";
import {
  fetchGoal,
  setGoal,
  clearGoal,
  compactThread,
  fetchTokenUsage,
  type TokenUsage,
  type ThreadGoal,
  moveThread,
  deleteThread,
} from "@/lib/threads-ext";
import { ensureProjectFolder, listProjects, projectWorkspaceFolder, type Project } from "@/lib/projects";
import type { InspectorTab } from "@/components/sections/ProjectInspectorSection";
import { fetchFreeCatalog, type FreeProviderHealth } from "@/lib/freeModels";
import { freeCatalogTone, type FreeCatalogTone } from "@/lib/freeCatalogTone";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import {
  ChatShellEmptyState,
  WorkspaceTopBar,
} from "@/components/chat-shell/ChatShell";
import { ChatHeader } from "@/components/chat/ChatHeader";
import { ChatInspectorColumn } from "@/components/chat/ChatInspectorColumn";
import { ComposerFooter } from "@/components/chat/ComposerFooter";
import {
  isCompanyPanel,
  type CompanyPanel,
  RegistrySection,
  SectionFallback,
  WorkspaceSections,
} from "@/components/chat/WorkspaceSections";
import { WorkspaceNavHeader } from "@/components/chat/WorkspaceNavHeader";
import { hideConfirmedEmptyDrafts, startHistoryArchive } from "@/components/chat/history-archive";
import {
  inspectorSurfaceVisible,
  matchesWideInspectorLayout,
  useWideInspectorLayout,
  CHAT_INSPECTOR_TABS,
  type ChatInspectorTab,
} from "@/components/chat/ChatInspector";
import { ShortcutLegend } from "@/components/chat/ShortcutLegend";
import { hasOpenOverlay, isEditableTarget } from "@/lib/a11y";
import {
  INSPECTOR_QUERY_PARAM,
  browserStorage,
  inspectorShortcutTab,
  parseInspectorTab,
  readThreadDraft,
  writeThreadDraft,
} from "@/lib/chat-experience";
import { Btn, ErrorBox } from "@/components/ui";
import { errMsg, pick, send } from "@/lib/http";
import {
  Shrink,
  ClipboardList,
  Search,
  Copy,
  Check,
  FileDown,
  PanelRight,
} from "lucide-react";

// Surfaces that only mount on demand: the bot drawer and the Ctrl+K palette.
// Each is its own chunk now instead of riding in the chat shell's first paint.
const BotDetailPanel = dynamic(
  () => import("@/components/bots/BotDetailPanel").then((m) => ({ default: m.BotDetailPanel })),
  { loading: () => null },
);
const OmnisearchModal = dynamic(
  () => import("@/components/chat-shell/OmnisearchModal").then((m) => ({ default: m.OmnisearchModal })),
  { loading: () => null },
);

/**
 * Health of the keyless free-model catalog, as the header should draw it.
 *
 * The derivation and its colour table live in `lib/freeCatalogTone.ts`, shared
 * with `FreeCatalogMenu` — the provider list behind this dot. They were defined
 * here as a self-contained block and are re-exported so existing importers keep
 * working; a second copy would let the trigger's dot disagree with the per-
 * provider dots it is a summary of.
 */
export {
  FREE_TONE_DOT,
  freeCatalogTone,
  type FreeCatalogTone,
} from "@/lib/freeCatalogTone";

/**
 * The model to restore from the saved composer preference.
 *
 * `initialSelectedModel` falls back to auto-routing when the saved id is not in
 * a non-empty catalog. That fallback is right when the operator never chose a
 * model, but wrong when this catalog read simply did not list their choice:
 * swapping it would silently discard a stored decision. Keep the saved id and
 * report that the catalog did not list it, so the caller can say so instead of
 * presenting the default as if it were the saved value.
 */
function restoredModelChoice(
  savedModel: string | null,
  models: readonly Pick<AIModel, "id">[],
): { model: string; missingFromCatalog: boolean } {
  const model = initialSelectedModel(savedModel, models);
  if (savedModel && model !== savedModel) {
    return { model: savedModel, missingFromCatalog: true };
  }
  return { model, missingFromCatalog: false };
}

/** Poll cadence while watching a run admitted before this page loaded. */
const RUN_WATCH_INTERVAL_MS = 4_000;

/**
 * Run states that still move on their own.
 *
 * A paused or awaiting-approval run waits for a person, so polling it forever
 * would be noise; terminal states are excluded for the same reason.
 */
const IN_FLIGHT_RUN_STATES: ReadonlySet<string> = new Set([
  "created",
  "planning",
  "ready",
  "running",
  "waiting_dependency",
  "waiting_tool",
  "verifying",
  "retrying",
]);

/** The thread's run that is still executing, if one is. */
function inFlightRun(
  runs: readonly { run_id: string; status: string }[],
): { run_id: string; status: string } | null {
  return (
    runs.find((run) => IN_FLIGHT_RUN_STATES.has(run.status.toLowerCase())) ??
    null
  );
}

export default function ChatView({
  initialView,
  initialRunId,
  initialThreadId,
}: {
  initialView?: WorkspaceView;
  initialRunId?: string | null;
  initialThreadId?: string | null;
} = {}) {
  const [threads, setThreads] = useState<Thread[]>([]);
  const [threadsLoading, setThreadsLoading] = useState(true);
  const [activeThreadId, setActiveThreadId] = useState<string | null>(
    initialThreadId ?? null,
  );
  // Async mutations may settle after the operator switches conversations.
  // Keep the committed render's selection available to those callbacks so they
  // can archive their result under the owning thread without repainting the
  // newly active conversation.
  const activeThreadIdRef = useRef(activeThreadId);
  activeThreadIdRef.current = activeThreadId;
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  // The rendered transcript window (see lib/transcript-window). Kept as state
  // so a reveal pins it and a thread switch resets it; the render derives the
  // effective start, so a stale entry never slices the wrong thread.
  const [windowState, setWindowState] = useState<TranscriptWindowState>({
    threadId: null,
    start: 0,
    pinned: false,
  });
  // The committed transcript, for async callbacks (the run watcher below)
  // that outlive the render that started them.
  const messagesRef = useRef(messages);
  messagesRef.current = messages;
  // The run this page is watching after a reload: `threadId` scopes it so a
  // later thread switch cannot mistake another thread's run for this one.
  const watchedRunRef = useRef<{ threadId: string; runId: string } | null>(null);
  // Runs whose completion already triggered one history re-read. A stale run
  // list must not watch them again and reload in a loop.
  const settledRunsRef = useRef<Set<string>>(new Set());
  const [models, setModels] = useState<AIModel[]>([]);
  const [selectedModel, setSelectedModel] = useState<string>("default");
  /**
   * Selected reasoning effort. `default` means "send nothing", so the model
   * entry's own default (or the provider's) applies. Reconciled against the
   * selected model on every change, so the trigger never shows a rung the
   * server would clamp.
   */
  const [reasoningEffort, setReasoningEffort] =
    useState<EffortChoice>(DEFAULT_EFFORT);
  /**
   * The canonical effort ladder and its labels, as declared by the server. The
   * fallbacks are the same seven rungs; a degraded read must still render a
   * working picker, so this is never left empty.
   */
  const [effortLadder, setEffortLadder] =
    useState<readonly string[]>(FALLBACK_LADDER);
  const [effortLabels, setEffortLabels] =
    useState<Readonly<Record<string, string>>>(FALLBACK_LABELS);
  /**
   * The composer draft.
   *
   * Seeded from this conversation's saved draft so a reload keeps what was
   * typed, and re-scoped on every thread change below: one shared string used
   * to carry a half-written prompt into whichever chat was opened next.
   */
  const [input, setInput] = useState<string>(() =>
    readThreadDraft(browserStorage(), initialThreadId ?? "new"),
  );
  /**
   * Messages kept from a busy run (D-14).
   *
   * Enter during a run used to be swallowed with no trace. The draft now moves
   * here, stays visible above the composer with a cancel action, and exactly
   * one item is handed to `sendMessage` each time a run settles. The state
   * machine lives in `components/chat/composer/queued-send.ts`; this shell owns
   * the run lifecycle that drives it.
   */
  const [queuedSends, setQueuedSends] = useState<QueuedSendState>(emptyQueuedSends);
  const queuedSendSequenceRef = useRef(0);
  /** The queue as of the latest render, for the settle effect below. */
  const queuedSendsRef = useRef(queuedSends);
  queuedSendsRef.current = queuedSends;
  /** The id already tried, so a refused dispatch waits instead of looping. */
  const lastQueuedDispatchRef = useRef<string | null>(null);
  const queueCurrentMessage = useCallback((text: string) => {
    queuedSendSequenceRef.current += 1;
    const id = `queued-${queuedSendSequenceRef.current}`;
    setQueuedSends((current) =>
      enqueueQueuedSend(current, { id, text, threadId: activeThreadId }),
    );
  }, [activeThreadId]);
  /** The scope the current draft belongs to (a thread id, or `new`). */
  const draftScopeRef = useRef<string>(initialThreadId ?? "new");
  /** The latest draft, for the switch effect that runs before the save effect. */
  const draftValueRef = useRef(input);
  useEffect(() => {
    draftValueRef.current = input;
    writeThreadDraft(browserStorage(), draftScopeRef.current, input);
  }, [input]);
  useEffect(() => {
    const next = activeThreadId ?? "new";
    if (draftScopeRef.current === next) return;
    // Save the outgoing draft under its own scope before loading the next one;
    // the [input] effect above will persist the restored text afterwards.
    writeThreadDraft(browserStorage(), draftScopeRef.current, draftValueRef.current);
    draftScopeRef.current = next;
    setInput(readThreadDraft(browserStorage(), next));
  }, [activeThreadId]);
  /**
   * Keep the selected model addressable in the picker's list.
   *
   * The trigger resolves its label from `models`; an id this catalog read did
   * not list (a saved selection from another deployment, or a catalog that
   * failed to load) used to render as "Default (auto-routed)" - a claim the
   * operator never made. Representing the selected id by itself keeps the chip
   * honest until the real catalog entry (or a new choice) replaces it, and the
   * entry carries no invented capabilities.
   */
  useEffect(() => {
    if (selectedModel === "default") return;
    setModels((current) =>
      current.some((model) => model.id === selectedModel)
        ? current
        : [...current, { id: selectedModel, name: selectedModel, provider: "" }],
    );
  }, [selectedModel]);
  const [isLoading, setIsLoading] = useState<boolean>(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [requestError, setRequestError] = useState<{
    threadId: string;
    message: string;
    draft: string;
    partial: string;
    partialArchived: boolean;
    partialTools?: ToolCall[];
    approvalId?: string;
  } | null>(null);
  const [offlineDismissed, setOfflineDismissed] = useState(false);
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  const abortRef = useRef<AbortController | null>(null);
  // The frame batcher of the stream in flight, so an unmount can drop work
  // queued for a tree that no longer exists.
  const streamBatchRef = useRef<FrameBatcher<() => void> | null>(null);

  // Live run status. The phase is derived from what the stream has actually
  // reported for THIS turn only, so a previous turn's tool calls are never
  // counted as current work. Absent (`null`) whenever no run is in flight.
  const activity = useMemo(
    () =>
      isLoading ? deriveActivity(messages.slice(currentTurn(messages))) : null,
    [messages, isLoading],
  );

  // Client-observed elapsed time for the running turn. The wire carries no
  // start timestamp, so this measures from when this client saw the run begin
  // and is cleared the moment the run ends — it never persists a stale clock.
  const [elapsedMs, setElapsedMs] = useState(0);
  const runStartedAtRef = useRef<number | null>(null);

  // Client-observed silence: when this browser last received ANY byte of the
  // current run's stream, heartbeat comments included. `null` means no reading
  // exists yet, which renders no notice at all rather than "0s quiet".
  const lastByteAtRef = useRef<number | null>(null);
  const [silence, setSilence] = useState<string | null>(null);
  const [streamReconnect, setStreamReconnect] = useState<{
    attempt: number;
    maxAttempts: number;
    phase: "waiting" | "connecting";
  } | null>(null);

  // Subagent tasks folded from `task_*` custom events for the current turn.
  // Cleared when a NEW run starts rather than when one ends, so the completed
  // tasks stay on screen as the receipt for the answer that follows them.
  const [subagentTasks, setSubagentTasks] = useState<SubagentTask[]>([]);

  // The agent's own execution plan, folded from `todos_updated` custom events.
  // Same lifecycle as `subagentTasks`: reset when a new run begins, and left
  // standing after the run so the finished plan reads as the receipt for the
  // answer rather than disappearing the moment the text settles.
  const [livePlan, setLivePlan] = useState<TodoPlan>(() => emptyTodoPlan());

  useEffect(() => {
    if (!isLoading) {
      runStartedAtRef.current = null;
      lastByteAtRef.current = null;
      setElapsedMs(0);
      setSilence(null);
      return;
    }
    if (runStartedAtRef.current === null) runStartedAtRef.current = Date.now();
    if (lastByteAtRef.current === null) lastByteAtRef.current = Date.now();
    const tick = () => {
      const now = Date.now();
      if (runStartedAtRef.current !== null)
        setElapsedMs(now - runStartedAtRef.current);
      // Same value every second until silence crosses the threshold, so this
      // costs no re-render in the normal case.
      setSilence(silenceNotice(lastByteAtRef.current, now));
    };
    tick();
    const timer = setInterval(tick, 1000);
    return () => clearInterval(timer);
  }, [isLoading]);

  // A queued stream batch is UI work for this tree; once the tree is gone its
  // frame must not run against unmounted setters.
  useEffect(() => {
    return () => {
      streamBatchRef.current?.cancel();
    };
  }, []);
  const activeRunRef = useRef(false);
  const [voiceConversationEnabled, setVoiceConversationEnabled] =
    useState(false);
  const voiceConversationEnabledRef = useRef(false);
  const [voiceTurnActive, setVoiceTurnActive] = useState(false);
  const [voiceResumeToken, setVoiceResumeToken] = useState(0);
  const voiceTurnRef = useRef(false);
  const voiceTurnGenerationRef = useRef(0);
  const voiceResumePendingRef = useRef(false);
  const voiceScopeRef = useRef<string | null>(null);

  // Multi-bot-profile state
  const [bots, setBots] = useState<BotProfile[]>([]);
  const [botsLoading, setBotsLoading] = useState<boolean>(true);
  /**
   * Why the last roster read failed, or null.
   *
   * Separate from `bots` because the two answer different questions. Empty
   * `bots` with a null error is "the server said there are no agents"; empty
   * `bots` with an error is "nobody could look". The composer's `@` palette
   * renders the second as unreadable rather than as an empty fleet.
   */
  const [botsError, setBotsError] = useState<string | null>(null);
  const [activeBot, setActiveBot] = useState<BotProfile | null>(null);
  /**
   * Deep-linkable workspace view.
   *
   * The initial value comes from the `initialView` prop, which `app/page.tsx`
   * resolves from `searchParams` **on the server**. It used to be derived here
   * from `window.location.search` behind a `typeof window === "undefined"`
   * guard, which made the two renders disagree by construction: the server saw
   * an empty query and rendered chat, the client saw `?view=<id>` and rendered
   * that view. Measured, not inferred — the SSR responses for `?view=chat`,
   * `?view=overview` and `?view=reliability` were byte-identical, so the server
   * was ignoring the parameter entirely and React threw a hydration mismatch on
   * every non-chat deep link, discarding the whole server-rendered tree.
   *
   * The `initialView` fallback below covers a mount that does not come from the
   * page (there is one: the bot profile route), and it deliberately starts at
   * `chat` rather than reading `window`, so it cannot reintroduce a mismatch.
   * The effect that follows only ever runs after hydration.
   */
  const [view, setViewState] = useState<WorkspaceView>(() => initialView ?? "chat");
  /**
   * Write the visible section into the URL.
   *
   * `mode` is `replace` for the post-hydration seed (a first paint is not a
   * navigation and must not add a history entry) and `push` for a real section
   * change, so Back/Forward walk the sections the operator actually visited.
   */
  const applyView = useCallback(
    (
      next: WorkspaceView,
      query: Readonly<Record<string, string>>,
      mode: "push" | "replace",
    ) => {
      setViewState(next);
      if (typeof window === "undefined") return;
      const url = workspaceViewUrlFor(next, window.location.pathname, query);
      const current = `${window.location.pathname}${window.location.search}`;
      if (current === url) return;
      if (mode === "push") window.history.pushState(null, "", url);
      else window.history.replaceState(null, "", url);
    },
    [],
  );
  /**
   * Switch the visible section and keep the URL in step with it.
   *
   * Every caller goes through this instead of the bare state setter it used to
   * be. A bare write left the URL describing the section the operator *landed*
   * on, so refresh, Back/Forward and a copied link all dropped the current
   * view. `explicit` wins over the query already in the URL, which is what lets
   * a caller that knows it is opening a specific project, company or room write
   * that filter into the link too.
   */
  const setView = useCallback(
    (next: WorkspaceView, explicit: Readonly<Record<string, string>> = {}) => {
      const params: Record<string, string> = {};
      if (typeof window !== "undefined") {
        for (const [key, value] of new URLSearchParams(window.location.search)) {
          params[key] = value;
        }
      }
      Object.assign(params, explicit);
      applyView(next, params, "push");
    },
    [applyView],
  );
  // A mount that did not receive `initialView` (the bot profile route) resolves
  // the URL itself — but only in an effect, which runs after hydration. Reading
  // `window` during the first render is what caused the mismatch documented
  // above, so it must never happen again on this path. The write is a
  // `replace`: seeding the view from the URL is not a navigation.
  useEffect(() => {
    if (initialView) return;
    const params = new URLSearchParams(window.location.search);
    // A deep-link target owns the initial section: `?project=`, `?company=`,
    // `?room=` and `?assignee=` are resolved by `applyUrlTargets` below, which
    // also writes the matching `?view=`. Seeding here first would rewrite the
    // URL to the bare section and destroy the target before the resolver
    // could read it.
    if (
      params.get("project") ||
      params.get("company") ||
      params.get("room") ||
      params.get("assignee")
    ) {
      return;
    }
    applyView(
      workspaceViewFromSearch(window.location.search),
      Object.fromEntries(params),
      "replace",
    );
  }, [initialView, applyView]);
  /**
   * `ui.shell_v2` - the grouped rail shell.
   *
   * Default **on**: the rail is the easy-to-navigate shell, so an unset
   * preference (a server-confirmed read with no stored value) turns it on;
   * only an explicit `enabled: false` opts back into the classic shell.
   * Read after mount rather than during render: the server cannot see the
   * stored preference, so a render-time read would make the first client
   * paint disagree with the server tree and discard it (the same hydration
   * failure the view seed above documents). A failed read keeps the classic
   * shell rather than presenting a default as the server's choice.
   */
  const [shellV2, setShellV2] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void readServerPreference<{ enabled?: boolean }>("ui.shell_v2").then((result) => {
      if (cancelled || !result.ok) return;
      if (result.value?.enabled !== false) setShellV2(true);
    });
    return () => {
      cancelled = true;
    };
  }, []);
  /**
   * `agents.workspace_v2` - the opt-in Agents workspace inside Bots.
   *
   * Default off: this first release keeps the classic `BotGallery`, and only a
   * server-confirmed `enabled: true` turns the workspace on. Read after mount
   * for the same hydration reason as `ui.shell_v2`, and a failed read keeps the
   * classic gallery rather than presenting a default as the server's choice.
   */
  /**
   * `ui.app_rail` - whether the labelled rail is collapsed to icons.
   *
   * Default expanded, read after mount for the same hydration reason as
   * `ui.shell_v2`. A failed read keeps the default; a failed write rolls the
   * toggle back rather than showing a state the server did not keep.
   */
  const [railCollapsed, setRailCollapsed] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void readServerPreference<{ collapsed?: boolean }>("ui.app_rail").then((result) => {
      if (cancelled || !result.ok) return;
      if (result.value?.collapsed === true) setRailCollapsed(true);
    });
    return () => {
      cancelled = true;
    };
  }, []);
  const toggleRail = () => {
    const next = !railCollapsed;
    setRailCollapsed(next);
    void writeServerPreference("ui.app_rail", { collapsed: next }).catch((error: unknown) => {
      setRailCollapsed(!next);
      flash(`The rail preference was not saved. ${errMsg(error)}`);
    });
  };
  const [agentsWorkspaceV2, setAgentsWorkspaceV2] = useState(false);
  useEffect(() => {
    let cancelled = false;
    void readServerPreference<{ enabled?: boolean }>("agents.workspace_v2").then((result) => {
      if (cancelled || !result.ok) return;
      if (result.value?.enabled === true) setAgentsWorkspaceV2(true);
    });
    return () => {
      cancelled = true;
    };
  }, []);
  /**
   * Who is operating this workspace.
   *
   * Resolved from storage rather than hardcoded, because the previous build
   * greeted every visitor as a developer's initials in five places. It is state
   * rather than a bare read so that naming yourself in Settings updates the top
   * bar and the landing greeting without a reload. `lib/operator.ts` is the only
   * place a name is resolved.
   */
  const [operator, setOperator] = useState(() => currentOperatorIdentity());
  /**
   * The project the Workforce view should show.
   *
   * Set when the operator opens a project from the Projects list, because the
   * deep per-project state (war-room, RSI, perpetual, canary, blueprints) lives
   * there behind its own dropdown — and that dropdown defaults to the first
   * project in the list, not the one being looked at. Without this, "open this
   * project's controls" lands on someone else's project.
   */
  const [focusedProjectId, setFocusedProjectId] = useState<string | null>(null);
  /**
   * One-shot request to open one project's *full* read from anywhere in the
   * shell (chat header, conversation footer, sidebar group, Companies row …).
   *
   * The full read is `ProjectInspectorSection`, which only exists inside
   * `ProjectsSection`, so a deep link has to switch the view *and* hand the
   * section the project it must open. `nonce` makes a repeat request for the
   * same project a new event: without it, asking for the project the section is
   * already showing would be a state change React sees as "unchanged".
   *
   * The section clears this through `onOpenProjectRequestHandled` once it has
   * opened the project, which is what stops the inspector from popping open
   * again on the next mount of the view — a kept request would re-fire every
   * time the operator came back to the Projects tab.
   */
  const [projectDetailRequest, setProjectDetailRequest] = useState<{
    projectId: string;
    nonce: number;
    /**
     * The inspector tab a caller asked for, when it named one.
     *
     * The sidebar's project menu uses this so "Knowledge" can land on the
     * project's memory tab instead of its overview — a project's memory is
     * project-scoped, while the workspace Memory view is scoped to the
     * conversation, so the two are not interchangeable.
     */
    tab?: InspectorTab | undefined;
  } | null>(null);
  const projectDetailNonceRef = useRef(0);
  const openProjectDetails = (projectId: string, tab?: InspectorTab) => {
    projectDetailNonceRef.current += 1;
    setProjectDetailRequest({ projectId, nonce: projectDetailNonceRef.current, tab });
    setView("projects", { project: projectId });
  };
  /**
   * One-shot request to open ONE project's board in the Kanban view.
   *
   * The board is shared across projects, so a bare view switch would land on
   * every project at once and the operator would have to re-pick the filter.
   * `KanbanSection` consumes this and clears it through the acknowledgement,
   * the same discipline as `projectDetailRequest`: a request left standing
   * re-fires on every later mount of the view.
   */
  const [projectBoardRequest, setProjectBoardRequest] = useState<{
    projectId: string;
    nonce: number;
  } | null>(null);
  const projectBoardNonceRef = useRef(0);
  const openProjectBoard = (projectId: string) => {
    projectBoardNonceRef.current += 1;
    setProjectBoardRequest({ projectId, nonce: projectBoardNonceRef.current });
    setView("kanban", { project: projectId });
  };
  /**
   * One-shot request to open the board ALREADY filtered to one bot's cards —
   * a bot page's "open their board" lands on THEIR lane, not every project
   * at once. Same nonce/acknowledge contract as `projectBoardRequest`.
   */
  const [boardAssigneeRequest, setBoardAssigneeRequest] = useState<{
    bot: string;
    nonce: number;
  } | null>(null);
  const boardAssigneeNonceRef = useRef(0);
  const openBoardAssignee = (bot: string) => {
    boardAssigneeNonceRef.current += 1;
    setBoardAssigneeRequest({ bot, nonce: boardAssigneeNonceRef.current });
    setView("kanban", { assignee: bot });
  };
  /**
   * One-shot request to open ONE message room in the Messages view.
   *
   * A project's room is named by the crew service, not by the client, so the
   * caller passes the name the server gave. Same nonce/acknowledge contract as
   * the two requests above.
   */
  const [roomOpenRequest, setRoomOpenRequest] = useState<{ name: string; nonce: number } | null>(null);
  const roomOpenNonceRef = useRef(0);
  const openRoomDetail = (name: string) => {
    roomOpenNonceRef.current += 1;
    setRoomOpenRequest({ name, nonce: roomOpenNonceRef.current });
    setView("messages", { room: name });
  };
  /** One-shot request to open ONE company in the Companies view. */
  const [companyOpenRequest, setCompanyOpenRequest] = useState<{
    companyId: string;
    nonce: number;
    panel?: "overview" | "workforce" | "work" | "projects" | "groups" | "budget" | "loop" | "approvals";
  } | null>(null);
  const companyOpenNonceRef = useRef(0);
  const openCompany = (companyId: string, panel?: "overview" | "workforce" | "work" | "projects" | "groups" | "budget" | "loop" | "approvals") => {
    companyOpenNonceRef.current += 1;
    setCompanyOpenRequest({ companyId, nonce: companyOpenNonceRef.current, ...(panel !== undefined ? { panel } : {}) });
    setView("company", { company: companyId, ...(panel ? { panel } : {}) });
  };
  const openEmployeeBot = (handle: string) => {
    const bot = bots.find((candidate) => candidate.name.toLowerCase() === handle.toLowerCase());
    if (!bot) {
      setNotice(`Bot profile ${handle} is not present in the roster`);
      return;
    }
    setBotsTab("profiles");
    setInspectedBot(bot);
    setView("bots");
  };
  /**
   * Resolve the deep-link targets in the current URL.
   *
   * Cross-route navigation cannot use the in-memory request above: the bot
   * detail page (`/bots/[name]`) is a separate route, and the only thing that
   * survives the jump is the URL. So the parameter is folded into the *same*
   * one-shot request the shell already owns rather than into a second
   * mechanism — one place decides which project/company/room is open, and the
   * nonce/ack contract (a request left standing re-fires on every later mount)
   * is inherited instead of reimplemented.
   *
   * `?project=` opens a project's full read, `?company=` (+ `?panel=`) opens a
   * company, and `?room=` opens a message room. The parameter is deliberately
   * left in the URL, so reloading or copying the link lands on the same target
   * again — and `popstate` reuses this exact resolver, which is what makes
   * Back/Forward restore the deep-linked target and not just the section.
   */
  const applyUrlTargets = () => {
    const params = new URLSearchParams(window.location.search);
    const projectId = params.get("project");
    const companyId = params.get("company");
    const room = params.get("room");
    const assignee = params.get("assignee");
    const view = params.get("view");
    if (view === "kanban") {
      // The board owns these params: a project filters the board, an assignee
      // filters to one bot's cards. Opening project DETAILS here would hijack
      // a board URL (a reload on `?view=kanban&project=X` used to land on the
      // project inspector with the board filter lost).
      if (projectId) openProjectBoard(projectId);
      else if (assignee) openBoardAssignee(assignee);
      return;
    }
    if (projectId) openProjectDetails(projectId);
    else if (companyId) openCompany(companyId, isCompanyPanel(params.get("panel")) ? params.get("panel") as CompanyPanel : undefined);
    else if (room) openRoomDetail(room);
  };
  // It runs once, after hydration, for the same reason the view seed above
  // does: reading `window` during the first render is what caused the SSR
  // mismatch documented there.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(applyUrlTargets, [openRoomDetail, openBoardAssignee, openProjectDetails, openCompany, openProjectBoard]);
  // Back/Forward now walk the section URLs `setView` writes. Re-derive both the
  // section and its deep-link target from the restored URL instead of leaving
  // the previous section on screen under the new address.
  useEffect(() => {
    const onPopState = () => {
      applyView(
        workspaceViewFromSearch(window.location.search),
        Object.fromEntries(new URLSearchParams(window.location.search)),
        "replace",
      );
      applyUrlTargets();
      // The inspector tab rides in the same URL, so Back/Forward restores the
      // panel too - not just the section around it.
      const requested = new URLSearchParams(window.location.search).get(
        INSPECTOR_QUERY_PARAM,
      );
      const tab = parseInspectorTab(
        requested,
        CHAT_INSPECTOR_TABS.map((entry) => entry.id),
      );
      if (tab) setActiveContextTab(tab);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [applyView, applyUrlTargets]);
  const voiceViewRef = useRef(view);
  const [settingsInitialTab, setSettingsInitialTab] = useState<
    "general" | "models" | "connectivity" | "appearance" | "diagnostics"
  >("general");
  const [botsTab, setBotsTab] = useState<"profiles" | "ops">("profiles");
  const [inspectedBot, setInspectedBot] = useState<BotProfile | null>(null);

  // Platform state.
  //
  // Every flag starts `null` — "not reported yet" — because `false` is a
  // server fact and the server has not been asked at this point in the
  // lifecycle. Seeding `false` made the first render assert diagnoses the
  // Gateway had never made: `AgentsSection` read `false` as "Agent management
  // is switched off / set agents_api.enabled=true" and System's header showed
  // "needs browser capability", both for as long as the bootstrap
  // `fetchFeatures()` call took to come back (or to fail). `fetchFeatures`
  // itself maps an unreachable Gateway to `null`, so `null` is also the value
  // the loader settles on when no answer ever arrives.
  const [features, setFeatures] = useState<FeatureFlags>({
    agentsApi: null,
    browserControl: null,
    mcpTasks: null,
    subagentBatches: null,
  });

  // Conversation helpers
  const [goal, setGoalText] = useState<string | null>(null);
  const [goalDetails, setGoalDetails] = useState<ThreadGoal | null>(null);
  const [goalReadError, setGoalReadError] = useState<string | null>(null);
  const [goalSaveError, setGoalSaveError] = useState<string | null>(null);
  // True while the thread-switch goal read is in flight: an absent strip line
  // must not momentarily claim "this conversation has no goal" before the
  // Gateway has answered.
  const [goalLoading, setGoalLoading] = useState(false);
  const [goalEditing, setGoalEditing] = useState(false);
  const [goalDetailsOpen, setGoalDetailsOpen] = useState(false);
  const [goalDraft, setGoalDraft] = useState("");
  const [usage, setUsage] = useState<TokenUsage | null>(null);
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [suggestionsOn, setSuggestionsOn] = useState(false);
  /**
   * The Gateway's follow-up-suggestions setting, or `null` when unknown.
   *
   * `suggestionsEnabled()` used to swallow a failed read as `false`, so a
   * gateway that simply did not answer rendered as "suggestions are off". The
   * tri-state lets the toggle below say *unknown* rather than assert a value
   * nobody reported.
   */
  const [suggestionsServerState, setSuggestionsServerState] = useState<
    boolean | null
  >(null);
  const [polishing, setPolishing] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [planMode, setPlanMode] = useState(false);
  // Transcript search: the bar is open, the query, and the index of
  // the current hit. Matches derive from `messages` via
  // `findTranscriptMatches` — no second copy of the list.
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchIndex, setSearchIndex] = useState(0);
  // Whether the reader has scrolled away from the live tail. Mirrors
  // `stickToBottomRef` as renderable state so the "Latest" pill can
  // appear exactly when auto-follow disarmed.
  const [scrolledUp, setScrolledUp] = useState(false);
  // Last transcript-export outcome, for the button's transient label.
  const [exported, setExported] = useState(false);
  // Agent workspace sheet: open state plus whether the operator
  // deliberately closed it (which disables auto-open for this thread).
  const [workspaceOpen, setWorkspaceOpen] = useState(false);
  const [workspaceDismissed, setWorkspaceDismissed] = useState(false);
  // True when the content effect, not the reader, selected the workspace tab.
  // Below xl the inspector is the modal Sheet, so that selection must not open
  // it by itself - the toggle carries the count until the reader asks.
  const [workspaceAutoOpened, setWorkspaceAutoOpened] = useState(false);
  const wideInspectorLayout = useWideInspectorLayout();
  // The inspector starts open where it is a column (xl and up) and closed where
  // it is the sheet: a modal covering the chat on first paint is not an
  // "open by default" any reader asked for.
  const [inspectorOpen, setInspectorOpen] = useState(matchesWideInspectorLayout);
  const inspectorVisible = inspectorSurfaceVisible({
    inspectorOpen,
    workspaceRequested: workspaceOpen,
    workspaceAutoOpened,
    isWideLayout: wideInspectorLayout,
  });
  /**
   * Mirror the open inspector tab into the address.
   *
   * `replaceState`, not `push`: switching a panel inside one conversation is
   * not a navigation, and it must not fill Back with tab changes. The rest of
   * the query (view, thread, project filters) is preserved.
   */
  const reflectInspectorTab = (tab: ChatInspectorTab) => {
    if (typeof window === "undefined") return;
    const params = new URLSearchParams(window.location.search);
    if (params.get(INSPECTOR_QUERY_PARAM) === tab) return;
    params.set(INSPECTOR_QUERY_PARAM, tab);
    const search = params.toString();
    window.history.replaceState(
      null,
      "",
      `${window.location.pathname}${search ? `?${search}` : ""}${window.location.hash}`,
    );
  };
  const openWorkspace = () => {
    setWorkspaceDismissed(false);
    setInspectorOpen(false);
    setWorkspaceOpen(true);
    setActiveContextTab("agent");
    setWorkspaceAutoOpened(false);
    reflectInspectorTab("agent");
  };
  const openInspector = (tab: ChatInspectorTab = "conversation") => {
    setWorkspaceDismissed(true);
    setWorkspaceOpen(false);
    setInspectorOpen(true);
    setActiveContextTab(tab);
    setWorkspaceAutoOpened(false);
    reflectInspectorTab(tab);
  };
  const toggleInspector = () => {
    if (inspectorOpen) {
      setInspectorOpen(false);
      setWorkspaceOpen(false);
      setWorkspaceAutoOpened(false);
      return;
    }
    if (workspaceOpen && workspaceAutoOpened) {
      // The content effect selected the workspace but could not reveal it at
      // this width; the reader's toggle is the reveal.
      setWorkspaceAutoOpened(false);
      setInspectorOpen(true);
      return;
    }
    openInspector();
  };
  // One tab row, one selection: choosing a non-agent tab leaves the workspace
  // (and disarms its auto-reveal); choosing Agent reopens it.
  const selectInspectorTab = (tab: ChatInspectorTab) => {
    if (tab === "agent") {
      openWorkspace();
      return;
    }
    openInspector(tab);
  };
  const closeInspector = () => {
    setInspectorOpen(false);
    setWorkspaceOpen(false);
    setWorkspaceDismissed(true);
    setWorkspaceAutoOpened(false);
  };
  const workspaceContent = useMemo(
    () => collectWorkspaceContent(messages),
    [messages],
  );
  // The count the content effect left waiting behind the toggle when it could
  // not open the sheet. Null means nothing is waiting.
  const inspectorBadge =
    workspaceOpen && !inspectorVisible ? workspaceContent.total : null;
  // A first turn that produces files/commands/pages/artifacts opens
  // the sheet on its own — the product of the session deserves to be
  // seen. An explicit close wins permanently for the thread, and a
  // thread switch re-arms the behaviour for the next conversation.
  useEffect(() => {
    setWorkspaceDismissed(false);
    setWorkspaceOpen(false);
    setWorkspaceAutoOpened(false);
    setInspectorOpen(matchesWideInspectorLayout());
  }, []);
  useEffect(() => {
    if (workspaceContent.total > 0 && !workspaceDismissed && !workspaceOpen) {
      setInspectorOpen(false);
      setWorkspaceOpen(true);
      setActiveContextTab("agent");
      setWorkspaceAutoOpened(true);
    }
  }, [workspaceContent.total, workspaceDismissed, workspaceOpen]);
  const closeWorkspace = () => {
    setWorkspaceOpen(false);
    setWorkspaceDismissed(true);
    setWorkspaceAutoOpened(false);
    // The workspace sheet's own close used to close its aside outright; the
    // one inspector surface must go with it.
    setInspectorOpen(false);
  };
  /**
   * Whether a message may delegate work to background subagents.
   *
   * Defaults OFF on purpose. The agent can only delegate when the server has
   * applied `subagent_enabled`, and the composer's request never asked for it —
   * so a prompt could not produce a working subagent at all, and no amount of
   * typing would change that. This is the opt-in that makes prompt-driven
   * delegation reachable, and it is a per-message decision because it spends
   * tokens and starts background workers.
   *
   * The default is `DEFAULT_DELEGATION_MODE` rather than a literal so the
   * composer's persistence and this initialiser cannot drift apart. `Composer`
   * owns the store and the catalog validation; this is just the seed.
   */
  const [delegationMode, setDelegationMode] = useState(DEFAULT_DELEGATION_MODE);
  // Swarm mode: an opt-in that dispatches the next prompt as a coordinator
  // swarm. Defaults off, persisted, reconciled against the modes this build
  // offers - the same discipline as delegationMode.
  const [swarmModeEnabled, setSwarmModeEnabled] = useState(false);
  const [swarmMode, setSwarmMode] = useState("auto");
  const [swarmConcurrency, setSwarmConcurrency] = useState(4);
  // Restore the stored swarm preference at page level, not when the modes
  // sheet opens: the preflight and the send label must reflect it on load.
  useSwarmPreferenceSync({
    enabled: swarmModeEnabled,
    mode: swarmMode,
    concurrency: swarmConcurrency,
    onEnabledChange: setSwarmModeEnabled,
    onModeChange: setSwarmMode,
    onConcurrencyChange: setSwarmConcurrency,
  });
  // The swarm this composer dispatch started, pinned so the board stays
  // visible until the swarm reaches a terminal state. Null when no swarm was
  // dispatched from here.
  const [pinnedSwarmId, setPinnedSwarmId] = useState<string | null>(null);
  // Which swarm's full board the run card has open, keyed by swarm id rather
  // than a boolean: a stale open flag can never mount the next swarm's board.
  const [openSwarmBoardFor, setOpenSwarmBoardFor] = useState<string | null>(null);
  const swarmBoardOpen =
    openSwarmBoardFor !== null && openSwarmBoardFor === pinnedSwarmId;
  // Safe per-run defaults. The Gateway applies the same middleware ceilings and
  // clamps these against process capacity; these settings only narrow them.
  const [subagentConcurrency, setSubagentConcurrency] = useState(1);
  const [subagentTotal, setSubagentTotal] = useState(3);
  const [slashCommands, setSlashCommands] = useState<SlashCommand[]>([]);
  const [slashCommandsError, setSlashCommandsError] = useState<string | null>(null);
  const [gatewayOk, setGatewayOk] = useState<boolean | null>(null);
  // Project scope for the active chat (creation + permission/selection in-chat).
  const [projects, setProjects] = useState<Project[]>([]);
  const [pendingProjectId, setPendingProjectId] = useState<string | null>(null);
  const [omnisearchOpen, setOmnisearchOpen] = useState(false);
  const [activeContextTab, setActiveContextTab] =
    useState<ChatInspectorTab>(() => {
      // The inspector tab is part of the address (`?inspector=files`), so a
      // reload or a shared link lands on the same panel. An unknown value
      // resolves to the default instead of selecting a retired panel.
      if (typeof window === "undefined") return "conversation";
      return (
        parseInspectorTab(
          new URLSearchParams(window.location.search).get(INSPECTOR_QUERY_PARAM),
          CHAT_INSPECTOR_TABS.map((tab) => tab.id),
        ) ?? "conversation"
      );
    });
  /** The shortcut legend dialog (opened with `?`). */
  const [shortcutLegendOpen, setShortcutLegendOpen] = useState(false);

  const localThreadMetaRef = useRef<Record<string, ThreadMeta>>({});
  const historyLoadGenerationRef = useRef(0);
  // Shared single-flight/liveness state for every read keyed to the open
  // thread: history, goal, runs and usage. StrictMode mounts each effect twice
  // in development, and a deep link to a thread the server no longer has used
  // to fan out one 404 per consumer per mount before the first 404 handler
  // could clear the selection.
  const [threadReads] = useState(createThreadReads);
  // Bumped by the reconnect notice's "Reload history" action; the history
  // effect below depends on it, so re-reading the open thread is a real
  // re-read of the same id rather than a no-op state write.
  const [historyReloadToken, setHistoryReloadToken] = useState(0);
  // Bumped by every user-initiated navigation. An in-flight run compares its
  // own generation against this before touching React state, so a run that
  // finishes after the user switched conversations can never paint into the
  // newly opened thread. The local archive write is still performed.
  const runGenerationRef = useRef(0);
  // Set while the background archiver is walking the server history, so a
  // manual Refresh does not start a second concurrent copy of the same work.
  const archiveInFlightRef = useRef(false);
  // Synchronous attachment lock: two rapid drops must not create two drafts.
  const attachmentLockRef = useRef(false);
  // Server conversation-list failure reason. Null means "the list loaded".
  const [bootstrapErrors, setBootstrapErrors] = useState<string[]>([]);
  const [serverHistoryError, setServerHistoryError] = useState<string | null>(
    null,
  );
  // Free-model catalog status (dynamic, auto-refreshed server-side TTL 300s).
  const [freeNote, setFreeNote] = useState<string | null>(null);
  const [freeRefreshing, setFreeRefreshing] = useState(false);
  const freeCatalogReadGenerationRef = useRef(0);
  const freeRefreshInFlightRef = useRef(false);
  /**
   * The per-provider rows behind the header sentence. `Free models: 8/10
   * healthy` is a claim with no evidence attached; `FreeCatalogMenu` renders
   * these, so the counts a reader can open are the same numbers that produced
   * the sentence. Retained across a failed read on purpose: the previous list
   * stays visible instead of being replaced by an empty one that would read as
   * "the server reported no providers".
   */
  const [freeProviders, setFreeProviders] = useState<FreeProviderHealth[]>([]);
  /**
   * Server-side read failure reason, `null` while the last read succeeded. This
   * is what lets the menu tell "no providers" apart from "nobody answered" —
   * two opposite claims that an empty list alone cannot distinguish.
   */
  const [freeReadError, setFreeReadError] = useState<string | null>(null);
  /** Verbatim server prose about candidate selection and its disclaimer. */
  const [freeSelectionMethod, setFreeSelectionMethod] = useState<string | null>(
    null,
  );
  const [freeDisclaimer, setFreeDisclaimer] = useState<string | null>(null);
  /**
   * Health of the keyless catalog, derived from the server's own per-provider
   * `healthy` flags. `unknown` is a first-class state: the server has not
   * measured any provider, which is neither healthy nor sick. This exists
   * because the header dot used to be a hardcoded `bg-emerald-500` that stayed
   * green through `0/10 healthy` and through a failed read.
   */
  const [freeTone, setFreeTone] = useState<FreeCatalogTone>("unknown");
  const {
    state: lionState,
    message: lionMessage,
    update: updateLion,
  } = useLionPetActivity({
    isLoading,
    hasApproval: messages.some((message) => Boolean(message.approvalRequest)),
  });

  // One timer, owned: two notices inside 4.5s used to schedule two independent
  // clears, and the *first* timer extinguished the second notice after up to a
  // fraction of its window. The handle is kept so a newer notice cancels the
  // pending clear of the older one.
  const noticeTimerRef = useRef<number | null>(null);
  const flash = (msg: string) => {
    setNotice(msg);
    if (noticeTimerRef.current !== null)
      window.clearTimeout(noticeTimerRef.current);
    noticeTimerRef.current = window.setTimeout(() => {
      setNotice(null);
      noticeTimerRef.current = null;
    }, 4500);
  };
  /**
   * Swap the Bots view between the Agents workspace and the classic gallery,
   * persisting the choice in `agents.workspace_v2`. The view changes first so
   * the toggle feels immediate; a failed write is reported rather than
   * silently leaving the next load in the other mode.
   */
  const setAgentsWorkspaceMode = (enabled: boolean) => {
    setAgentsWorkspaceV2(enabled);
    // The mode belongs to the profiles surface; show it instead of flipping a
    // toggle whose result would stay hidden behind the Team ops tab.
    setBotsTab("profiles");
    void writeServerPreference("agents.workspace_v2", { enabled }).catch((error: unknown) => {
      flash(`The Agents workspace preference could not be saved: ${errMsg(error)}`);
    });
  };
  // Clear a pending notice timer on unmount so it cannot setState afterwards.
  useEffect(() => () => {
    if (noticeTimerRef.current !== null) window.clearTimeout(noticeTimerRef.current);
  }, []);

  /**
   * Confirm a composer preference write before announcing it. The UI changes
   * optimistically so the selector feels immediate, but the previous choice is
   * restored when the backend rejects the write.
   */
  const persistComposerPreference = async (
    previous: { model: string; effort: EffortChoice },
    payload: { selected_model: string; reasoning_effort: string | null },
  ) => {
    try {
      await writeServerPreference("composer.model", payload, () => {
        setSelectedModel(previous.model);
        setReasoningEffort(previous.effort);
      });
    } catch {
      flash("Model settings could not be saved — previous choice restored.");
    }
  };

  // Gateway connectivity is a changing fact, not a mount-time snapshot. It used
  // to be probed exactly once, inside the mount effect: the offline banner and
  // the header pill froze at whatever was true when the tab loaded, so
  // restarting the Gateway left "Backend not connected" up until a full reload,
  // and a Gateway that went down mid-session never produced the banner at all.
  // The probe re-runs on an interval, on the browser's own network
  // transitions, and when the tab returns to the foreground — each a moment
  // where the answer can genuinely have changed.
  const probeGateway = useCallback(() => {
    fetchOpsStatus()
      .then(() => {
        setGatewayOk(true);
        // A dismissal belongs to the outage that caused it. Once the Gateway
        // answers again, the next real outage has to warn again rather than
        // inherit a dismissed state from five minutes ago.
        setOfflineDismissed(false);
      })
      .catch(() => setGatewayOk(false));
  }, []);

  useEffect(() => {
    probeGateway();
    // While the state is still unknown the UI renders "Connecting to
    // Gateway…" in three surfaces (top bar, bell, vitals). A transient first
    // failure (dev server or gateway still warming up) used to leave that
    // unknown state up for a full 30 s interval; re-probe quickly until the
    // first answer arrives.
    const earlyId = window.setTimeout(probeGateway, 2_500);
    const settleId = window.setTimeout(probeGateway, 8_000);
    const id = window.setInterval(probeGateway, 30_000);
    const onVisibility = () => {
      if (document.visibilityState === "visible") probeGateway();
    };
    window.addEventListener("online", probeGateway);
    window.addEventListener("offline", probeGateway);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearTimeout(earlyId);
      window.clearTimeout(settleId);
      window.clearInterval(id);
      window.removeEventListener("online", probeGateway);
      window.removeEventListener("offline", probeGateway);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [probeGateway]);

  // Provider health can change while this chat remains open. Re-read the
  // gateway's cached catalog while the tab is foregrounded; this is a read,
  // not a probe, so only the explicit Refresh action performs live checks.
  useEffect(() => {
    let disposed = false;
    const refreshSnapshot = async () => {
      if (
        disposed ||
        document.visibilityState !== "visible" ||
        freeRefreshInFlightRef.current
      )
        return;
      const generation = ++freeCatalogReadGenerationRef.current;
      try {
        const catalog = await fetchFreeCatalog();
        if (disposed || generation !== freeCatalogReadGenerationRef.current)
          return;
        const { providers, updatedAt } = catalog;
        setFreeProviders(providers);
        setFreeSelectionMethod(catalog.selectionMethod ?? null);
        setFreeDisclaimer(catalog.disclaimer ?? null);
        setFreeReadError(null);
        setFreeNote(freeCatalogHeadline(providers, updatedAt));
        setFreeTone(freeCatalogTone(providers));
      } catch (error) {
        if (disposed || generation !== freeCatalogReadGenerationRef.current)
          return;
        setFreeReadError(errMsg(error));
        setFreeNote("Free catalog unreachable — keyless router may be down.");
        setFreeTone("unknown");
      }
    };
    const interval = window.setInterval(() => void refreshSnapshot(), 30_000);
    const onVisibility = () => {
      if (document.visibilityState === "visible") void refreshSnapshot();
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      disposed = true;
      window.clearInterval(interval);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);

  const persistLocalHistory = async (
    operation: () => Promise<void>,
    failureMessage: string,
  ): Promise<boolean> => {
    try {
      await operation();
      return true;
    } catch (error) {
      flash(`${failureMessage} ${errMsg(error)}`);
      return false;
    }
  };

  /**
   * The server's own reason for a failed run, read from the durable record.
   *
   * Best-effort: a run that cannot be read adds no reason rather than a
   * guessed one, and never hides the failure card itself.
   */
  const readRunFailure = async (
    threadId: string,
    runId: string,
  ): Promise<string | null> => {
    try {
      const run = await fetchRun(threadId, runId);
      return run.error;
    } catch {
      return null;
    }
  };

  useEffect(() => {
    voiceConversationEnabledRef.current = voiceConversationEnabled;
  }, [voiceConversationEnabled]);

  // Voice is scoped to this ChatView/thread. A local thread id can be remapped
  // to its server id during the first voice turn, so that transition is kept;
  // explicit navigation paths also stop the mode below.
  useEffect(() => {
    voiceViewRef.current = view;
    const nextScope = `${view}:${activeThreadId || "new"}`;
    const previousScope = voiceScopeRef.current;
    if (previousScope !== null && previousScope !== nextScope) {
      const previousView = previousScope.split(":", 1)[0];
      const nextView = nextScope.split(":", 1)[0];
      const localThreadRemap =
        voiceTurnRef.current && previousView === "chat" && nextView === "chat";
      if (!localThreadRemap) {
        if (voiceTurnRef.current) abortRef.current?.abort();
        voiceTurnGenerationRef.current += 1;
        voiceTurnRef.current = false;
        voiceResumePendingRef.current = false;
        voiceConversationEnabledRef.current = false;
        setVoiceConversationEnabled(false);
        cancelSpeech();
      }
    }
    voiceScopeRef.current = nextScope;
  }, [view, activeThreadId]);

  useEffect(() => {
    if (isLoading || !voiceResumePendingRef.current) return;
    voiceResumePendingRef.current = false;
    setVoiceResumeToken((token) => token + 1);
  }, [isLoading]);

  useEffect(
    () => () => {
      if (voiceTurnRef.current) abortRef.current?.abort();
      voiceTurnGenerationRef.current += 1;
      voiceTurnRef.current = false;
      voiceResumePendingRef.current = false;
      cancelSpeech();
    },
    [],
  );

  const stopVoiceForNavigation = () => {
    // Every user-initiated navigation goes through here, so this is the one
    // place that invalidates an in-flight run's React state writes.
    runGenerationRef.current += 1;
    // Subagent progress is per-turn UI state; a receipt from the thread the
    // user just left must not appear under the one they opened.
    setSubagentTasks([]);
    // The pinned swarm board is per-turn for the same reason as the task
    // receipt: the previous thread's swarm is not this thread's work.
    setPinnedSwarmId(null);
    // The execution plan is per-turn for the same reason the task receipt is:
    // a plan belonging to the thread the user just left must not appear under
    // the one they opened.
    setLivePlan(emptyTodoPlan());
    setStreamReconnect(null);
    if (voiceTurnRef.current) abortRef.current?.abort();
    voiceTurnGenerationRef.current += 1;
    voiceTurnRef.current = false;
    voiceResumePendingRef.current = false;
    voiceConversationEnabledRef.current = false;
    setVoiceTurnActive(false);
    setVoiceConversationEnabled(false);
    cancelSpeech();
  };

  /** Force a live re-discovery of free providers (probe = real health check). */
  const refreshFreeCatalog = async () => {
    freeRefreshInFlightRef.current = true;
    const generation = ++freeCatalogReadGenerationRef.current;
    setFreeRefreshing(true);
    try {
      const [catalog, mList] = await Promise.all([
        fetchFreeCatalog({ refresh: true, probe: true }),
        fetchAvailableModels(),
      ]);
      if (generation !== freeCatalogReadGenerationRef.current) return;
      const { providers, updatedAt } = catalog;
      setModels(mList);
      setFreeProviders(providers);
      setFreeSelectionMethod(catalog.selectionMethod ?? null);
      setFreeDisclaimer(catalog.disclaimer ?? null);
      setFreeReadError(null);
      const healthy = providers.filter((p) => p.healthy === true).length;
      setFreeNote(freeCatalogHeadline(providers, updatedAt));
      // Same rule as the mount read: the dot follows the server's count.
      setFreeTone(freeCatalogTone(providers));
      flash(
        providers.length === 0
          ? "Free catalog refreshed: no providers."
          : `Free catalog refreshed: ${healthy}/${providers.length} healthy.`,
      );
    } catch (error) {
      if (generation !== freeCatalogReadGenerationRef.current) return;
      // The server's reason, not a generic failure, and the previous rows stay
      // on screen — replacing them with an empty list here would present a
      // broken read as a catalog that has no providers.
      setFreeReadError(errMsg(error));
      setFreeNote("Free catalog refresh failed — keyless router may be down.");
      setFreeTone("unknown");
      flash("Free catalog refresh failed.");
    } finally {
      freeRefreshInFlightRef.current = false;
      if (generation === freeCatalogReadGenerationRef.current)
        setFreeRefreshing(false);
    }
  };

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

  // The thread the network-bubble timeline is read for. `local-*` ids are
  // browser-only archive rows, and the outage timeline is a server-side durable
  // record, so there is nothing to read for them and asking would be a guaranteed
  // 404 every poll. A thread the server already confirmed unusable is excluded
  // for the same reason: the recovery is about to clear it.
  const networkWaitThreadId = useMemo(
    () =>
      activeThreadId &&
      !activeThreadId.startsWith("local-") &&
      !activeThreadId.startsWith("new-") &&
      !threadReads.isGone(activeThreadId)
        ? activeThreadId
        : null,
    [activeThreadId, threadReads],
  );
  const activeProjectThreadCount = useMemo(
    () =>
      activeProjectId
        ? threads.filter(
            (thread) =>
              // A browser-only draft is not a project conversation the
              // project's own list can show, so it must not inflate the count.
              !thread.thread_id.startsWith("local-") &&
              thread.projectId === activeProjectId,
          ).length
        : null,
    [threads, activeProjectId],
  );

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

  // Keep the resolved identity in step with Settings, and with other browser
  // tabs. `storage` never fires in the tab that wrote the value, so the module
  // also dispatches its own event; subscribing to both covers every case.
  useEffect(
    () => subscribeOperatorName(() => setOperator(currentOperatorIdentity())),
    [],
  );

  // Initial load: complete local archive first (instant), then merge every
  // server page. Read failures keep the local archive visible and are surfaced
  // instead of being converted into a convincing empty history.
  useEffect(() => {
    async function init() {
      const selectionGeneration = runGenerationRef.current;
      // The composer preference is a cheap, independent read. Start it before
      // the heavyweight bootstrap below and apply it as soon as it answers, so
      // a slow catalog/thread list cannot leave the operator's saved model
      // looking like the default for the whole load.
      const composerPrefPromise = readServerPreference<{
        selected_model?: string | null;
        reasoning_effort?: string | null;
      }>("composer.model").then((preference) => {
        if (runGenerationRef.current === selectionGeneration && preference.ok) {
          const saved = preference.value?.selected_model ?? null;
          if (saved) setSelectedModel(saved);
          const savedEffort = preference.value?.reasoning_effort ?? null;
          if (savedEffort) setReasoningEffort(savedEffort);
        }
        return preference;
      });
      const publishThreads = (snapshot: Thread[]) => setThreads((current) => {
        if (runGenerationRef.current === selectionGeneration) return snapshot;
        // A late hydration snapshot must not erase a thread admitted or edited
        // while initialization was awaiting the archive/runtime.
        const byId = new Map(snapshot.map((thread) => [thread.thread_id, thread]));
        for (const thread of current) byId.set(thread.thread_id, thread);
        return Array.from(byId.values()).sort((a, b) => (b.updated_at || "").localeCompare(a.updated_at || ""));
      });
      let localMessages: Record<string, ChatMessage[]> | undefined;
      try {
        const local = await loadStore();
        localThreadMetaRef.current = local.meta;
        localMessages = local.messages;
        if (local.warning) flash(local.warning);
        if (local.threads.length > 0) {
          const sorted = [...local.threads].sort((a, b) =>
            (b.updated_at || "").localeCompare(a.updated_at || ""),
          );
          publishThreads(sorted);
          setActiveThreadId((current) => {
            if (runGenerationRef.current !== selectionGeneration) return current;
            const firstThread = sorted[0];
            return current || (firstThread ? firstThread.thread_id : current);
          });
        }
      } catch (error) {
        // Undefined here makes the empty-draft check read the archive itself,
        // and it degrades to "hide nothing" if that read fails too.
        localMessages = undefined;
        flash(`Local history could not be opened. ${errMsg(error)}`);
      }

      // One failed mount read must not hide the whole workspace. Each surface
      // is read independently; a rejection is disclosed by its own banner
      // while every other surface still renders.
      const [threadsSettled, catalogSettled, botsSettled, featuresSettled, suggSettled] =
        await Promise.allSettled([
          fetchThreadsResult(),
          fetchModelCatalog(),
          // The roster is the one surface that renders last-message previews and
          // unread badges, so it is the caller that opts into the projection.
          fetchBotsResult({ activity: true }),
          fetchFeatures(),
          suggestionsEnabled(),
        ]);
      const failed: string[] = [];
      const threadResult = threadsSettled.status === "fulfilled"
        ? threadsSettled.value
        : { ok: false as const, error: errMsg(threadsSettled.reason) };
      const effortCatalog = catalogSettled.status === "fulfilled"
        ? catalogSettled.value
        : null;
      const bList = botsSettled.status === "fulfilled"
        ? botsSettled.value
        : { ok: false as const, error: errMsg(botsSettled.reason) };
      const feats = featuresSettled.status === "fulfilled"
        ? featuresSettled.value
        : null;
      const suggOn = suggSettled.status === "fulfilled" ? suggSettled.value : null;
      if (catalogSettled.status === "rejected") failed.push(`Model catalog: ${errMsg(catalogSettled.reason)}`);
      if (featuresSettled.status === "rejected") failed.push(`Workspace capabilities: ${errMsg(featuresSettled.reason)}`);
      if (suggSettled.status === "rejected") failed.push(`Follow-up setting: ${errMsg(suggSettled.reason)}`);
      setBootstrapErrors(failed);
      const mList = effortCatalog?.models ?? [];
      const serverThreads = threadResult.ok
        ? (await hideConfirmedEmptyDrafts(threadResult.value, localMessages))
            .visible
        : [];
      if (!threadResult.ok) {
        setServerHistoryError(threadResult.error);
        flash(`Server history is unavailable. ${threadResult.error}`);
      } else {
        setServerHistoryError(null);
        if (threadResult.incomplete) {
          flash(
            `Chat list is incomplete — ${threadResult.incomplete}. Showing what loaded.`,
          );
        }
      }
      const merged = await mergeThreads(serverThreads);
      publishThreads(merged);
      // Keep the whole history on this computer without blocking first paint.
      if (threadResult.ok)
        startHistoryArchive(serverThreads, archiveInFlightRef, flash);
      if (effortCatalog) setModels(mList);
      if (effortCatalog?.reasoningEffortLevels.length)
        setEffortLadder(effortCatalog.reasoningEffortLevels);
      if (effortCatalog && Object.keys(effortCatalog.reasoningEffortLabels).length > 0)
        setEffortLabels(effortCatalog.reasoningEffortLabels);
      const composerPref = await composerPrefPromise;
      // A failed read keeps whatever the operator is using now; only a server
      // answer is allowed to change the model or effort.
      let initialModel = selectedModel;
      let initialEffort: EffortChoice = reasoningEffort;
      if (composerPref.ok) {
        const savedModel = composerPref.value?.selected_model ?? null;
        const restored = restoredModelChoice(savedModel, mList);
        initialModel = restored.model;
        if (restored.missingFromCatalog && savedModel) {
          flash(
            `The saved model ${savedModel} is not in the current model catalog; it stays selected until you choose another.`,
          );
        }
        // A stored effort is only restored when the model that will serve it
        // actually declares that rung.
        const savedEffort = composerPref.value?.reasoning_effort ?? null;
        initialEffort = savedEffort
          ? reconcileEffortForModel(savedEffort, mList.find((m) => m.id === initialModel) ?? null)
          : DEFAULT_EFFORT;
        if (savedEffort && initialEffort === DEFAULT_EFFORT) {
          await persistComposerPreference(
            { model: initialModel, effort: initialEffort },
            { selected_model: initialModel, reasoning_effort: null },
          );
        }
      } else {
        flash(`Composer preferences could not be read. ${composerPref.reason} — current choices kept.`);
      }
      setSelectedModel(initialModel);
      setReasoningEffort(initialEffort);
      setActiveThreadId(
        (prev) => {
          if (runGenerationRef.current !== selectionGeneration) return prev;
          const firstThread = merged[0];
          return prev || (firstThread ? firstThread.thread_id : null);
        },
      );
      // A failed roster read is disclosed, never turned into an empty fleet. The `@`
      // tag palette reads this: "no agents available" after a failed read is a
      // claim about the workspace that nothing measured.
      if (bList.ok) {
        setBots(bList.value);
        setBotsError(null);
      } else {
        setBotsError(bList.error);
        flash(`Agent roster unavailable. ${bList.error}`);
      }
      setBotsLoading(false);
      // Keep the "unknown" feature state when the read failed; asserting false
      // would tell the operator a capability is disabled without measuring it.
      if (feats) setFeatures(feats);
      // A `null` here means the Gateway did not report the setting, so the
      // session toggle starts off and the UI reports "unknown" rather than
      // claiming suggestions are disabled.
      setSuggestionsServerState(suggOn);
      setSuggestionsOn(suggOn === true);
      // Projects for the in-chat scope picker; an unavailable list is not an
      // authoritative empty project set.
      listProjects()
        .then(setProjects)
        .catch((error) => {
          setProjects([]);
          flash(`Projects are unavailable. ${errMsg(error)}`);
        });
      // Free-model catalog: dynamic server view, never fabricated client-side.
      //
      // The status dot is derived from the server's own health count, not
      // hardcoded. It used to be an unconditional `bg-emerald-500`, so a
      // catalog the server had just reported as `0/10 healthy` still wore a
      // solid green dot — an optimistic success for something nobody confirmed.
      // `null` health (the server did not measure a provider) is its own state
      // and gets the muted dot, because "unmeasured" is neither healthy nor sick.
      const renderFree = (catalog: {
        providers: {
          name: string;
          healthy: boolean | null;
          eligible: boolean;
        }[];
        updatedAt?: string | null;
        selectionMethod?: string | null;
        disclaimer?: string | null;
      }) => {
        const { providers, updatedAt } = catalog;
        // Retain the rows so the dropdown can show *which* providers produced
        // these counts, not just how many there were.
        setFreeProviders(providers as FreeProviderHealth[]);
        setFreeSelectionMethod(catalog.selectionMethod ?? null);
        setFreeDisclaimer(catalog.disclaimer ?? null);
        setFreeReadError(null);
        setFreeNote(freeCatalogHeadline(providers, updatedAt));
        // No measured provider means the server has not answered for any of
        // them: that is unknown, so the dot stays neutral rather than green.
        setFreeTone(freeCatalogTone(providers));
      };
      const freeCatalogGeneration = ++freeCatalogReadGenerationRef.current;
      fetchFreeCatalog()
        .then((catalog) => {
          if (freeCatalogGeneration === freeCatalogReadGenerationRef.current)
            renderFree(catalog);
        })
        .catch((error) => {
          if (freeCatalogGeneration !== freeCatalogReadGenerationRef.current)
            return;
          setFreeReadError(errMsg(error));
          setFreeNote("Free catalog unreachable — keyless router may be down.");
          // A failed read is not a healthy catalog. The old code left the
          // previous green dot in place through this catch.
          setFreeTone("unknown");
        });
      // Lightweight liveness probe for the header status pill — moved out of
      // this mount effect; see `probeGateway` below.
      // Shortcut commands for the "/" palette (quiet if unavailable).
      listCommands()
        .then((rows) => {
          setSlashCommands(rows);
          setSlashCommandsError(null);
        })
        .catch((error) => {
          // An empty list would claim the registry has no commands when the
          // truth is that it could not be read.
          setSlashCommands([]);
          setSlashCommandsError(`Command registry unavailable — ${errMsg(error)}`);
        });
      setThreadsLoading(false);
    }
    void init().catch((error) => {
      flash(`Workspace initialization failed. ${errMsg(error)}`);
      setBotsLoading(false);
      setThreadsLoading(false);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const refreshBots = async () => {
    setBotsLoading(true);
    // Keep the activity projection on refresh: a manual refresh that silently
    // dropped unread badges would make a read look like a write.
    //
    // This had no `try`/`catch`, so a failed roster read rejected out of an
    // async handler, skipped `setBotsLoading(false)`, and left the sidebar
    // stuck on its skeleton for the life of the page - plus an unhandled
    // rejection in the console. The failure is now surfaced with the server's
    // reason and the loading state always clears in `finally`.
    try {
      const result = await fetchBotsResult({ activity: true });
      if (!result.ok) {
        // The existing roster stays on screen: an empty grid would be
        // indistinguishable from "the workspace has no agents", which is a claim
        // the failed read cannot make. The reason is kept for the tag palette.
        setBotsError(result.error);
        flash(`Agent roster unavailable. ${result.error}`);
        return;
      }
      setBots(result.value);
      setBotsError(null);
      if (activeBot) {
        const fresh = result.value.find((b) => b.name === activeBot.name);
        if (fresh) setActiveBot(fresh);
      }
    } finally {
      setBotsLoading(false);
    }
  };

  /**
   * Union of server + locally stored threads.
   *
   * The merge is field-wise with the same two exceptions as
   * `history-store.mergeThreadFields`: an absent/empty field means the server
   * did not mention it (an older Gateway omits `bot_name` / `project_id`), so
   * the locally known value must survive. An explicit `null` is the server
   * saying "unassigned" and does clear it — otherwise a chat just moved out of
   * a project would keep that scope forever.
   */
  const mergeThreads = async (serverList: Thread[]): Promise<Thread[]> => {
    let localThreads: Thread[] = [];
    try {
      localThreads = (await loadStore()).threads;
    } catch (error) {
      console.error("Local chat metadata is unavailable:", error);
    }
    const byId = new Map<string, Thread>(
      localThreads.map((thread) => [thread.thread_id, thread]),
    );
    for (const serverThread of serverList) {
      const local = byId.get(serverThread.thread_id);
      const merged: Thread = { ...(local ?? ({} as Thread)) };
      for (const [key, value] of Object.entries(serverThread)) {
        if (value === undefined || value === "") continue;
        (merged as unknown as Record<string, unknown>)[key] = value;
      }
      merged.thread_id = serverThread.thread_id;
      byId.set(serverThread.thread_id, merged);
      try {
        await upsertLocalThread(merged);
      } catch (error) {
        console.error(
          `Local metadata write failed for thread ${serverThread.thread_id}:`,
          error,
        );
      }
    }
    return Array.from(byId.values()).sort((a, b) =>
      (b.updated_at || "").localeCompare(a.updated_at || ""),
    );
  };

  const reloadThreads = async (selectId?: string) => {
    setThreadsLoading(true);
    try {
      const result = await fetchThreadsResult();
      if (!result.ok) {
        // A failed refresh keeps the currently listed conversations visible.
        setServerHistoryError(result.error);
        throw new Error(result.error);
      }
      setServerHistoryError(null);
      const { visible, notes } = await hideConfirmedEmptyDrafts(result.value);
      if (result.incomplete) {
        flash(
          `Chat list is incomplete — ${result.incomplete}. Showing what loaded.`,
        );
      } else if (notes.length > 0) {
        const firstNote = notes[0];
        if (firstNote !== undefined) flash(firstNote);
      }
      const merged = await mergeThreads(visible);
      setThreads(merged);
      if (selectId) setActiveThreadId(selectId);
      else if (
        activeThreadId &&
        !merged.some((thread) => thread.thread_id === activeThreadId)
      ) {
        const firstThread = merged[0];
        setActiveThreadId(firstThread ? firstThread.thread_id : null);
      }
      if (!archiveInFlightRef.current)
        startHistoryArchive(visible, archiveInFlightRef, flash);
    } finally {
      setThreadsLoading(false);
    }
  };

  // Fetch the complete message feed + goal + usage when the thread changes.
  useEffect(() => {
    if (!activeThreadId) {
      historyLoadGenerationRef.current += 1;
      setMessages([]);
      setGoalText(null);
      setGoalDetails(null);
      setGoalReadError(null);
      setGoalSaveError(null);
      setGoalLoading(false);
      setGoalEditing(false);
      setGoalDetailsOpen(false);
      setUsage(null);
      setSuggestions([]);
      return;
    }
    if (activeThreadId.startsWith("local-") || activeThreadId.startsWith("new-")) {
      const generation = ++historyLoadGenerationRef.current;
      const draftId = activeThreadId;
      setMessages([]);
      setGoalText(null);
      setGoalDetails(null);
      setGoalReadError(null);
      setGoalSaveError(null);
      setGoalLoading(false);
      setGoalEditing(false);
      setGoalDetailsOpen(false);
      setUsage(null);
      setSuggestions([]);
      // Admission-in-flight drafts have no server identity. Existing local-only
      // archives may hydrate locally, but must never query the runtime.
      if (!isLoading) void loadStore().then((store) => {
        if (historyLoadGenerationRef.current === generation) setMessages(store.messages[draftId] || []);
      }).catch((error) => flash(`The local draft history could not be read. ${errMsg(error)}`));
      return;
    }
    async function loadMessages() {
      const generation = historyLoadGenerationRef.current + 1;
      historyLoadGenerationRef.current = generation;
      const threadId = activeThreadId!;
      /**
       * The server says this id is not a usable conversation: it was deleted
       * (404), the id is malformed (400), or a stale id was restored from this
       * computer. Leaving it selected keeps the network-wait poller, the
       * subagent-batch poller, the goal read and the token-usage read firing
       * errors forever. Drop it from every place it is persisted and fall back
       * to a fresh conversation instead.
       *
       * Runs at most once per id: the two StrictMode effect instances would
       * otherwise clear and flash twice for the same dead link.
       */
      const recoverMissingThread = () => {
        if (!threadReads.claimRecovery(threadId)) return;
        setThreads((previous) =>
          previous.filter((thread) => thread.thread_id !== threadId),
        );
        delete localThreadMetaRef.current[threadId];
        setActiveThreadId(null);
        if (typeof window !== "undefined") {
          const params = new URLSearchParams(window.location.search);
          if (params.get("thread") === threadId) {
            params.delete("thread");
            const search = params.toString();
            window.history.replaceState(
              null,
              "",
              `${window.location.pathname}${search ? `?${search}` : ""}${window.location.hash}`,
            );
          }
        }
        void persistLocalHistory(
          () => removeLocalThread(threadId),
          "The conversation is gone from the server, but its local copy could not be removed.",
        );
        flash(
          "That conversation no longer exists on the server, so it was removed from this computer.",
        );
      };
      // A re-entered dead link recovers from the remembered verdict instead of
      // repeating the verdict fan-out.
      if (threadReads.isGone(threadId)) {
        recoverMissingThread();
        return;
      }
      setGoalReadError(null);
      // Never leave a previous conversation's goal and controls attached to
      // this thread while its history and server goal are still loading.
      setGoalText(null);
      setGoalDetails(null);
      setGoalSaveError(null);
      setGoalEditing(false);
      setGoalDetailsOpen(false);
      setGoalLoading(true);

      // Goal state is small and independent from the potentially paginated
      // history/archive reads. Start it immediately so a slow history request
      // cannot leave a reopened conversation displaying only its cached goal.
      async function loadGoal() {
        if (threadReads.isGone(threadId)) return;
        try {
          // The reload token is the read generation: a reload must not join a
          // goal read started before it and apply the older answer.
          const threadGoal = await threadReads.read(
            "goal",
            threadId,
            () => fetchGoal(threadId),
            historyReloadToken,
          );
          if (historyLoadGenerationRef.current !== generation) return;
          setGoalLoading(false);
          setGoalReadError(null);
          setGoalDetails(threadGoal.goal ? threadGoal : null);
          if (threadGoal.goal) {
            setGoalText(threadGoal.goal);
            localThreadMetaRef.current[threadId] = {
              ...(localThreadMetaRef.current[threadId] || {
                botName: null,
                goal: null,
              }),
              goal: threadGoal.goal,
            };
            void persistLocalHistory(
              () => setThreadMeta(threadId, { goal: threadGoal.goal! }),
              "The goal loaded, but its local copy could not be updated.",
            );
          } else {
            // A successful empty response is authoritative: clear a stale local
            // copy instead of presenting it as the active server goal.
            setGoalText(null);
            localThreadMetaRef.current[threadId] = {
              ...(localThreadMetaRef.current[threadId] || { botName: null, goal: null }),
              goal: null,
            };
            void persistLocalHistory(
              () => setThreadMeta(threadId, { goal: null }),
              "The server confirmed that this chat has no goal, but the local copy could not be cleared.",
            );
          }
        } catch (error) {
          // A tombstoned thread is being recovered by the history read; that
          // is not a goal failure to report.
          if (error instanceof ThreadGoneError) return;
          if (historyLoadGenerationRef.current === generation) {
            setGoalLoading(false);
            setGoalDetails(null);
            setGoalReadError(errMsg(error));
            setGoalText(localThreadMetaRef.current[threadId]?.goal || null);
          }
        }
      }
      void loadGoal();

      let history: Awaited<ReturnType<typeof fetchThreadHistoryResult>>;
      try {
        history = await threadReads.read(
          "history",
          threadId,
          () => fetchThreadHistoryResult(threadId),
          historyReloadToken,
        );
      } catch (error) {
        // Tombstoned between the check above and this call: recover without
        // asking the server again.
        if (error instanceof ThreadGoneError) {
          recoverMissingThread();
          return;
        }
        throw error;
      }
      if (historyLoadGenerationRef.current !== generation) return;

      if (!history.ok && isUnusableThreadStatus(history.status)) {
        threadReads.markGone(threadId);
        recoverMissingThread();
        return;
      }

      if (history.ok) {
        let cached: ChatMessage[] = [];
        try {
          cached = (await loadStore()).messages[threadId] || [];
        } catch (error) {
          flash(
            `Server history loaded, but the local archive could not be read. ${errMsg(error)}`,
          );
        }
        if (historyLoadGenerationRef.current !== generation) return;
        // A partial page is real history: show what arrived, but say so, and
        // still archive it so the local copy keeps the messages we do have.
        if (history.incomplete) {
          flash(
            `This chat's history is only partially loaded — ${history.incomplete}.`,
          );
        }
        setMessages(history.value.length > 0 ? history.value : cached);
        if (history.value.length > 0) {
          await persistLocalHistory(
            () => setLocalMessages(threadId, history.value),
            "The server history loaded, but the complete local archive could not be updated.",
          );
        }
      } else {
        let cached: ChatMessage[] = [];
        try {
          cached = (await loadStore()).messages[threadId] || [];
        } catch (error) {
          if (historyLoadGenerationRef.current === generation) {
            setMessages([]);
            flash(
              `Neither server nor local history could be loaded. ${history.error}; ${errMsg(error)}`,
            );
          }
          return;
        }
        if (historyLoadGenerationRef.current !== generation) return;
        setMessages(cached);
        flash(
          `Showing the saved local copy because server history failed. ${history.error}`,
        );
      }

      try {
        const tokenUsage = await threadReads.read(
          "usage",
          threadId,
          () => fetchTokenUsage(threadId),
          historyReloadToken,
        );
        if (historyLoadGenerationRef.current === generation)
          setUsage(tokenUsage);
      } catch {
        if (historyLoadGenerationRef.current === generation) setUsage(null);
      }
      if (historyLoadGenerationRef.current === generation) setSuggestions([]);
    }
    void loadMessages();
  }, [activeThreadId, historyReloadToken, threadReads, persistLocalHistory, isLoading, flash]);

  /**
   * A run admitted before this page loaded keeps executing on the server, but
   * the history snapshot only holds what was persisted when it loaded. Watch
   * the thread's in-flight run and re-read the thread when it settles, so the
   * answer appears without a second manual reload. A run that failed while we
   * were away also raises the ordinary failure card, with the server's own
   * reason and the last prompt as the retry draft - the run record is the
   * durable evidence that the ephemeral stream error lost.
   */
  useEffect(() => {
    if (
      !activeThreadId ||
      activeThreadId.startsWith("local-") ||
      activeThreadId.startsWith("new-")
    ) {
      return;
    }
    if (isLoading) {
      // This tab is streaming its own run; it paints as events arrive.
      watchedRunRef.current = null;
      return;
    }
    const threadId = activeThreadId;
    const watchedRunId = () =>
      watchedRunRef.current?.threadId === threadId
        ? watchedRunRef.current.runId
        : null;
    let cancelled = false;
    let timer: number | null = null;
    const poll = async () => {
      if (cancelled) return;
      // A thread the server already confirmed missing must not be read again,
      // even by a retry timer that outlived its effect.
      if (threadReads.isGone(threadId)) return;
      let runs: Awaited<ReturnType<typeof listThreadRuns>>;
      try {
        runs = await threadReads.read("runs", threadId, () =>
          listThreadRuns(threadId),
        );
      } catch (error) {
        // A 400 or 404 is a verdict about the id, not a transient failure:
        // remember it so the history recovery clears the thread, and never
        // enter the retry loop.
        if (isUnusableThreadStatus(httpStatusOf(error))) {
          threadReads.markGone(threadId);
          return;
        }
        if (threadReads.isGone(threadId)) return;
        // A failed check is not a verdict: keep watching and try again.
        timer = window.setTimeout(() => void poll(), RUN_WATCH_INTERVAL_MS);
        return;
      }
      if (cancelled) return;
      // A run that already settled once is not watched again: a momentarily
      // stale list must not turn the completion into a reload loop.
      const live = inFlightRun(
        runs.filter((run) => !settledRunsRef.current.has(run.run_id)),
      );
      const watched = watchedRunId();
      if (watched !== null) {
        if (live && live.run_id === watched) {
          timer = window.setTimeout(() => void poll(), RUN_WATCH_INTERVAL_MS);
          return;
        }
        watchedRunRef.current = null;
        settledRunsRef.current.add(watched);
        const settled = runs.find((run) => run.run_id === watched);
        const status = settled?.status.toLowerCase() ?? "";
        if (settled?.error && (status === "failed" || status === "cancelled")) {
          const lastUser = messagesRef.current
            .filter((message) => message.role === "user")
            .at(-1);
          setRequestError({
            threadId,
            message: chatRequestErrorMessage({
              kind: "stream",
              detail: settled.error,
              supportId: null,
            }),
            draft: lastUser?.content ?? "",
            partial: "",
            partialArchived: true,
          });
        }
        setHistoryReloadToken((token) => token + 1);
        return;
      }
      if (!live) {
        // Another invocation of this effect may have started watching while
        // this read was in flight (React re-mounts effects in development).
        // Keep this poller alive so the watch is never stranded with no timer.
        if (watchedRunRef.current?.threadId === threadId) {
          timer = window.setTimeout(() => void poll(), RUN_WATCH_INTERVAL_MS);
        }
        return;
      }
      watchedRunRef.current = { threadId, runId: live.run_id };
      timer = window.setTimeout(() => void poll(), RUN_WATCH_INTERVAL_MS);
    };
    void poll();
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [activeThreadId, isLoading, threadReads]);

  // The Gateway attaches the latest completion verdict to the persisted goal
  // when a run ends. Refresh that state once per run so the goal bar reports
  // measured continuation/evaluation data instead of staying at its initial
  // prompt-only snapshot.
  const goalRunWasLoadingRef = useRef(false);
  useEffect(() => {
    if (isLoading) {
      goalRunWasLoadingRef.current = true;
      return;
    }
    if (!goalRunWasLoadingRef.current) return;
    goalRunWasLoadingRef.current = false;
    if (!activeThreadId || activeThreadId.startsWith("local-") || activeThreadId.startsWith("new-")) return;

    let cancelled = false;
    const threadId = activeThreadId;
    // The thread is already known dead: the history recovery owns it, and a
    // goal read here would only produce another 404.
    if (threadReads.isGone(threadId)) return;
    void fetchGoal(threadId).then((threadGoal) => {
      if (cancelled) return;
      setGoalReadError(null);
      setGoalDetails(threadGoal.goal ? threadGoal : null);
      setGoalText(threadGoal.goal);
      if (threadGoal.goal) {
        localThreadMetaRef.current[threadId] = {
          ...(localThreadMetaRef.current[threadId] || { botName: null, goal: null }),
          goal: threadGoal.goal,
        };
        void persistLocalHistory(
          () => setThreadMeta(threadId, { goal: threadGoal.goal! }),
          "The latest goal status loaded, but its local copy could not be updated.",
        );
      } else {
        localThreadMetaRef.current[threadId] = {
          ...(localThreadMetaRef.current[threadId] || { botName: null, goal: null }),
          goal: null,
        };
        void persistLocalHistory(
          () => setThreadMeta(threadId, { goal: null }),
          "The server confirmed that this chat has no active goal, but the local copy could not be cleared.",
        );
      }
    }).catch((error) => {
      if (!cancelled) setGoalReadError(errMsg(error));
    });
    return () => { cancelled = true; };
  }, [activeThreadId, isLoading, threadReads, persistLocalHistory]);

  // Restore this conversation's specialist bot once bots are known.
  useEffect(() => {
    if (!activeThreadId || bots.length === 0) return;
    // A just-committed draft enters `threads` before the local metadata ref is
    // rehydrated. Resolve the draft's botName too, or activating it clears the
    // selected specialist in the middle of its first turn.
    const name =
      localThreadMetaRef.current[activeThreadId]?.botName ||
      threads.find((thread) => thread.thread_id === activeThreadId)?.botName ||
      null;
    setActiveBot(name ? bots.find((bot) => bot.name === name) || null : null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeThreadId, bots, threads]);

  // Auto-scroll follows the answer only while the reader is already at the
  // bottom. Without that test, every SSE frame called
  // `scrollIntoView({behavior:"smooth"})`, so scrolling up to re-read the start
  // of a streaming answer fought the viewport back down for the whole run.
  // Opening another conversation also animated through the entire history
  // instead of simply showing the conversation selected, so a thread change
  // jumps instead of gliding. `prefers-reduced-motion` is checked here because
  // this scroll is issued from JavaScript, which the global
  // `prefers-reduced-motion` stylesheet rule cannot reach.
  const stickToBottomRef = useRef(true);
  const jumpScrollRef = useRef(true);
  useEffect(() => {
    stickToBottomRef.current = true;
    jumpScrollRef.current = true;
  }, []);
  useEffect(() => {
    if (!stickToBottomRef.current) return;
    const reduce =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const behavior: ScrollBehavior =
      reduce || jumpScrollRef.current ? "auto" : "smooth";
    messagesEndRef.current?.scrollIntoView({ behavior });
    jumpScrollRef.current = false;
  }, []);
  const handleTranscriptScroll = () => {
    const el = transcriptRef.current;
    if (!el) return;
    // 80px of slack: a trackpad's momentum or a scrollbar drag to the very end
    // must not by itself re-arm following.
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
    stickToBottomRef.current = atBottom;
    // Mirror as state for the "Latest" pill. Same-value sets are cheap.
    setScrolledUp(!atBottom);
  };

  /** Scroll the transcript back to the live tail and re-arm auto-follow. */
  const jumpToLatest = () => {
    stickToBottomRef.current = true;
    setScrolledUp(false);
    messagesEndRef.current?.scrollIntoView({ behavior: "auto" });
  };

  // Transcript search hits, derived from the messages on screen.
  // A new prompt clears the bar: hits belong to the transcript
  // that produced them, not to whatever arrives next.
  const searchMatches = useMemo(
    () =>
      searchOpen
        ? findTranscriptMatches(messages.map(toSearchable), searchQuery)
        : [],
    [messages, searchOpen, searchQuery],
  );
  const searchCurrent =
    searchMatches.length > 0
      ? searchMatches[
          ((searchIndex % searchMatches.length) + searchMatches.length) %
            searchMatches.length
        ]
      : null;
  const searchCurrentIndex = searchCurrent
    ? searchMatches.findIndex((m) => m.messageId === searchCurrent.messageId)
    : -1;

  // The current hit's index in the message list, for the transcript window.
  const hitIndex = searchCurrent
    ? messages.findIndex((m) => m.id === searchCurrent.messageId)
    : -1;
  // The window rendered this pass. An entry recorded for another thread is
  // ignored until the effect below catches up, so a switch never slices with
  // the previous thread's position.
  const effectiveWindow =
    windowState.threadId === activeThreadId
      ? windowState
      : {
          threadId: activeThreadId,
          start: initialStart(messages.length),
          pinned: false,
        };
  const windowStart = ensureIndexVisible(
    effectiveWindow.start,
    hitIndex >= 0 ? hitIndex : null,
    messages.length,
  );
  // Advance the remembered window after each render: bounded at the live tail,
  // frozen while the operator reads history, always covering a search hit.
  useEffect(() => {
    setWindowState((prev) =>
      nextWindowState(prev, {
        threadId: activeThreadId,
        total: messages.length,
        hitIndex: hitIndex >= 0 ? hitIndex : null,
        scrolledUp,
      }),
    );
  }, [activeThreadId, messages.length, hitIndex, scrolledUp]);

  /** Step the current hit and scroll it into view. */
  const stepSearch = (direction: 1 | -1) => {
    if (searchMatches.length === 0) return;
    const next =
      (searchIndex + direction + searchMatches.length) % searchMatches.length;
    setSearchIndex(next);
    const target = searchMatches[next];
    if (!target) return;
    // The message card carries its own anchor; a missing anchor
    // fails silently rather than throwing the transcript.
    //
    // Deferred one frame: a hit outside the rendered window is only
    // mounted by the commit that applies the new index (the window
    // expands to cover it), so querying now could find nothing.
    requestAnimationFrame(() => {
      document
        .querySelector(`[data-message-id="${CSS.escape(target.messageId)}"]`)
        ?.scrollIntoView({ behavior: "smooth", block: "center" });
    });
  };

  // Keep the index inside the list as the query or transcript changes.
  useEffect(() => {
    setSearchIndex(0);
  }, []);

  const closeSearch = () => {
    setSearchOpen(false);
    setSearchQuery("");
    setSearchIndex(0);
  };

  // Ctrl/Cmd+F opens transcript search — except while typing in a
  // field, where the browser's own find must win.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "f") return;
      const target = e.target as HTMLElement | null;
      const typing =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable);
      if (typing) return;
      e.preventDefault();
      setSearchOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /** Download the visible conversation as Markdown. */
  const downloadTranscript = () => {
    const markdown = exportTranscript(messages);
    const blob = new Blob([markdown], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = exportFilename();
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    setExported(true);
    setTimeout(() => setExported(false), 2000);
  };

  /** Copy the visible conversation as Markdown. */
  const copyTranscript = async () => {
    try {
      await navigator.clipboard.writeText(exportTranscript(messages));
      setExported(true);
      setTimeout(() => setExported(false), 2000);
    } catch {
      /* clipboard unavailable — the button simply stays un-checked */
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
    setPendingProjectId(null);
    setActiveThreadId(null);
    setMessages([]);
    setGoalText(null);
    setGoalDetails(null);
    setGoalReadError(null);
    setUsage(null);
    setSuggestions([]);
    setRequestError(null);
    setView("chat");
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

  /**
   * The global shortcut handler.
   *
   * Kept in a ref so the one window listener never goes stale: the handler
   * closes over the current inspector state, but re-subscribing on every
   * render would churn the listener for no benefit. Editable targets keep
   * their keys except for the modified chords, which cannot be mistaken for
   * typing.
   */
  const globalShortcutRef = useRef<(event: KeyboardEvent) => void>(() => {});
  globalShortcutRef.current = (event: KeyboardEvent) => {
    if (event.defaultPrevented || event.repeat) return;
    // An overlay (sheet, dialog, palette, roster drawer) owns the keyboard
    // while it is open. Escape is the one key it expects to route, and the
    // overlay's own trap handles it; everything else would act behind a modal.
    if (hasOpenOverlay() && event.key !== "Escape") return;
    const editable = isEditableTarget(event.target);
    const modifier = event.ctrlKey || event.metaKey;
    if (modifier && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "i") {
      // The inspector only exists in the chat view; toggling it from another
      // section would change state nobody can see.
      if (view !== "chat") return;
      event.preventDefault();
      toggleInspector();
      return;
    }
    if (modifier && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "n") {
      event.preventDefault();
      handleNewChat();
      return;
    }
    const tabIndex = inspectorShortcutTab(
      {
        altKey: event.altKey,
        ctrlKey: event.ctrlKey,
        metaKey: event.metaKey,
        shiftKey: event.shiftKey,
        key: event.key,
      },
      CHAT_INSPECTOR_TABS.length,
    );
    if (tabIndex !== null) {
      if (view !== "chat") return;
      event.preventDefault();
      const tab = CHAT_INSPECTOR_TABS[tabIndex];
      if (tab) selectInspectorTab(tab.id);
      return;
    }
    if (event.key === "Escape") {
      if (shortcutLegendOpen) {
        setShortcutLegendOpen(false);
        return;
      }
      // An overlay (sheet, dialog, palette) owns Escape while it is open.
      if (hasOpenOverlay()) return;
      if (inspectorVisible) closeInspector();
      return;
    }
    if (!editable && event.key === "?" && !modifier && !event.altKey) {
      // A dialog or sheet owns the keyboard while it is open; stacking the
      // legend on top would give two Escape handlers.
      if (hasOpenOverlay()) return;
      event.preventDefault();
      setShortcutLegendOpen((open) => !open);
    }
  };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => globalShortcutRef.current(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  /**
   * A starter is a draft, not a send.
   *
   * It fills the composer and stops there: the operator can edit the prompt,
   * add context or abandon it, and nothing runs until they press Enter. That is
   * the whole difference between a suggestion and a canned message, so this
   * handler deliberately touches only the draft state.
   */
  const handlePickStarter = (prompt: string) => {
    setInput(prompt);
  };

  /** Owner of a thread: server metadata first, local meta fallback. */
  const threadOwner = (thread: Thread): string | null => {
    if (thread.botName) return thread.botName;
    return localThreadMetaRef.current[thread.thread_id]?.botName || null;
  };

  /** Pick a specialist and scope history + projects to its space. */
  const rememberBot = (bot: BotProfile | null) => {
    stopVoiceForNavigation();
    setActiveBot(bot);
    if (!bot) return;
    const mine = threads
      .filter((t) => threadOwner(t) === bot.name)
      .sort((a, b) => (b.updated_at || "").localeCompare(a.updated_at || ""));
    const pick = mine[0] || null;
    setActiveThreadId(pick ? pick.thread_id : null);
    if (!pick) setMessages([]);
    if (pick) {
      localThreadMetaRef.current[pick.thread_id] = {
        ...(localThreadMetaRef.current[pick.thread_id] || {
          botName: null,
          goal: null,
        }),
        botName: bot.name,
      };
      void persistLocalHistory(
        () => setThreadMeta(pick.thread_id, { botName: bot.name }),
        "The bot link loaded, but its local copy could not be updated.",
      );
    }
  };

  const handleChatWithBot = (bot: BotProfile) => {
    stopVoiceForNavigation();
    setActiveBot(bot);
    setInspectedBot(null);
    setPendingProjectId(null);
    setActiveThreadId(null);
    setMessages([]);
    setGoalText(null);
    setGoalDetails(null);
    setGoalReadError(null);
    setUsage(null);
    setSuggestions([]);
    setRequestError(null);
    setView("chat");
  };

  /**
   * Roster rows reduced to what a tag needs.
   *
   * `normalizeBot` already guarantees `name`, `role` and `department`
   * are strings, so nothing here invents a value. `status` stays null when the
   * server did not report one rather than becoming a fabricated lifecycle word;
   * `model` stays null when the server did not report one rather than becoming
   * a fabricated model name.
   */
  const mentionAgents = useMemo<MentionAgent[]>(
    () =>
      bots.map((b) => ({
        handle: b.name,
        displayName: b.display_name || b.name,
        role: b.role,
        department: b.department,
        status: b.status,
        avatar: b.avatar || "",
        model: typeof b.model === "string" ? b.model : null,
        capabilities: Array.isArray(b.capabilities) ? b.capabilities : [],
      })),
    [bots],
  );

  /**
   * Whether the roster behind the tag palette is readable.
   *
   * `botsLoading` is reported as `loading` rather than folded into `ready`: a
   * palette answering "no agents available" during the first read would claim an
   * empty fleet before anyone asked the server.
   */
  const mentionAgentsState: "loading" | "ready" | "unavailable" = botsLoading
    ? "loading"
    : botsError
      ? "unavailable"
      : "ready";

  /**
   * Make `handle` the agent this chat runs on, from a `@` tag.
   *
   * Reuses `rememberBot`, so a tag switch and a sidebar pick take the same path
   * — including re-scoping history to that agent's conversations. A handle the
   * roster did not report is refused with a disclosure rather than switching to
   * a profile nobody loaded.
   */
  const switchAgentFromTag = useCallback(
    (handle: string) => {
      const target = bots.find((b) => b.name === handle);
      if (!target) {
        flash(
          `No agent named "${handle}" is in the roster, so the conversation was not switched.`,
        );
        return;
      }
      rememberBot(target);
      flash(`This chat now runs on ${target.display_name || target.name}.`);
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [bots, flash, rememberBot],
  );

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
        prepared: Record<string, unknown>;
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
      } catch (_e) {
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
  // The queued-send effect below is keyed on run lifecycle, not on this
  // function's identity (which changes every render), so it reads the latest
  // send path through a ref instead of capturing a stale closure.
  const sendMessageRef = useRef(sendMessage);
  sendMessageRef.current = sendMessage;

  const handleVoiceTranscript = async (text: string) => {
    const content = text.trim();
    if (
      !content ||
      !voiceConversationEnabledRef.current ||
      voiceViewRef.current !== "chat"
    )
      return;
    if (activeRunRef.current) {
      // A final endpoint can race a manual run. Keep the session alive without
      // creating a second run; the normal run guard remains authoritative.
      voiceResumePendingRef.current = true;
      return;
    }
    if (voiceTurnRef.current) return;
    const generation = voiceTurnGenerationRef.current;
    voiceTurnRef.current = true;
    setVoiceTurnActive(true);
    try {
      await sendMessage(content, { voiceTurn: true });
    } catch (error) {
      flash(
        `Voice turn failed: ${error instanceof Error ? error.message : String(error)}`,
      );
    } finally {
      voiceTurnRef.current = false;
      if (generation === voiceTurnGenerationRef.current) {
        setVoiceTurnActive(false);
        // A navigation/stop during the run owns the outcome; do not resume into
        // a different thread or resurrect a user-disabled conversation.
        if (
          voiceConversationEnabledRef.current &&
          voiceViewRef.current === "chat"
        ) {
          setVoiceResumeToken((token) => token + 1);
        }
      }
    }
  };

  const handleSubmit = () => {
    const text = input.trim();
    if (!text) return;
    // Slash shortcuts run directly instead of starting an agent run.
    if (text.startsWith("/")) {
      runSlash(text);
      return;
    }
    // A busy run must not swallow the message (D-14): keep it in the visible
    // queue and let the settle effect below send it exactly once.
    if (isLoading || activeRunRef.current) {
      queueCurrentMessage(input);
      setInput("");
      return;
    }
    sendMessage(input);
  };

  /**
   * Dispatch one queued message when a run settles.
   *
   * The item leaves the queue in the same synchronous step that starts the
   * send: `sendMessage` re-checks admission (busy, lock, empty text) before its
   * first await, and this effect only runs when those same checks are clear, so
   * a taken item is always accepted - it can neither vanish nor be sent twice.
   * `lastQueuedDispatchRef` keeps the effect idempotent across the re-renders
   * that accompany one settle.
   */
  useEffect(() => {
    if (isLoading || activeRunRef.current) return;
    const { state, next } = takeNextQueuedSend(queuedSendsRef.current, activeThreadId);
    if (!next) {
      lastQueuedDispatchRef.current = null;
      return;
    }
    if (lastQueuedDispatchRef.current === next.id) return;
    lastQueuedDispatchRef.current = next.id;
    setQueuedSends(state);
    // `sendMessage` clears the composer for the message it sends; this draft is
    // not that message, so it is put back instead of being destroyed.
    const draft = draftValueRef.current;
    sendMessageRef.current(next.text);
    if (draft) setInput(draft);
  }, [isLoading, activeThreadId, queuedSends]);

  /** Execute a "/command" and show its result right in the chat. */
  const runSlash = async (command: string) => {
    if (activeRunRef.current || isLoading) {
      // A silently dropped command is indistinguishable from a typo: nothing
      // runs and nothing says why. Keep the line in the composer and say what
      // blocked it, so it can be re-sent once the run finishes.
      flash(
        "That shortcut was not run because a run is already in progress. Wait for it to finish (or press Stop), then send it again.",
      );
      return;
    }
    activeRunRef.current = true;
    cancelSpeech();
    let currentThreadId = activeThreadId;
    if (!currentThreadId || currentThreadId.startsWith("local-")) {
      const localId = currentThreadId || `local-${Date.now()}`;
      const existingDraft = threads.find((thread) => thread.thread_id === localId);
      const scope = draftProjectScope(pendingProjectId);
      const draft: Thread = existingDraft ?? {
        thread_id: localId,
        title: command.slice(0, 30),
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
        botName: activeBot?.name ?? null,
        projectId: scope.projectId,
      };
      await persistLocalHistory(
        () => upsertLocalThread(draft),
        "The shortcut chat could not be saved on this computer.",
      );
      if (!currentThreadId) {
        setThreads((prev) => [draft, ...prev]);
        setActiveThreadId(localId);
      }
      currentThreadId = localId;
      let serverId: string | null = null;
      try {
        serverId = await createThread(command.slice(0, 30), {
          botName: activeBot?.name ?? null,
          projectId: scope.projectId,
          workspace: scope.workspace,
        });
      } catch (error) {
        flash(`Could not create a server chat, so the shortcut was not run. ${errMsg(error)}`);
        setInput(command);
        setIsLoading(false);
        activeRunRef.current = false;
        return;
      }
      if (serverId) {
        const serverThread: Thread = { ...draft, thread_id: serverId };
        try {
          const savedMeta = await remapThreadId(localId, serverThread);
          if (savedMeta) localThreadMetaRef.current[serverId] = savedMeta;
        } catch (error) {
          flash(
            `The shortcut chat exists on the server, but its local id could not be remapped. ${errMsg(error)}`,
          );
        }
        setThreads((prev) =>
          prev.map((t) => (t.thread_id === localId ? serverThread : t)),
        );
        setActiveThreadId(serverId);
        setPendingProjectId(null);
        currentThreadId = serverId;
      }
      if (!serverId) {
        flash("Could not create a server chat, so the shortcut was not run. The command is still in the composer.");
        setInput(command);
        setIsLoading(false);
        activeRunRef.current = false;
        return;
      }
    }
    const tid = currentThreadId;
    const userMsg: ChatMessage = {
      id: `user-${Date.now()}`,
      role: "user",
      content: command,
      createdAt: new Date().toISOString(),
    };
    setMessages((prev) => [...prev, userMsg]);
    await persistLocalHistory(
      () => appendLocalMessages(tid, [userMsg]),
      "Your message is visible, but its local archive write failed.",
    );
    setInput("");
    setIsLoading(true);
    setSubagentTasks([]);
    setPinnedSwarmId(null);
    setLivePlan(emptyTodoPlan());
    updateLion("working", "Running that shortcut...");
    const reply = async (content: string) => {
      const assistantMsg: ChatMessage = {
        id: `asst-${Date.now()}`,
        role: "assistant",
        content,
        createdAt: new Date().toISOString(),
      };
      setMessages((prev) => [...prev, assistantMsg]);
      await persistLocalHistory(
        () => appendLocalMessages(tid, [assistantMsg]),
        "The shortcut result is visible, but its local archive write failed.",
      );
    };
    try {
      const out = await executeCommand(command, { thread_id: tid });
      await reply(out);
      updateLion("success", "Shortcut complete. The desk is clear.", 3600);
    } catch (e) {
      await reply(
        `Couldn't run that shortcut: ${e instanceof Error ? e.message : "unknown error"}`,
      );
      updateLion("error", "That shortcut hit a snag. Nothing was lost.");
    } finally {
      setIsLoading(false);
      activeRunRef.current = false;
    }
  };

  /** Stop button: halt the stream, then cancel the run server-side (best effort). */
  const handleStop = async () => {
    updateLion(
      "waiting",
      "Stopping safely. Checking the last safe checkpoint...",
    );
    abortRef.current?.abort();
    cancelSpeech();
    if (voiceTurnRef.current) {
      voiceTurnGenerationRef.current += 1;
      voiceTurnRef.current = false;
      voiceResumePendingRef.current = false;
      voiceConversationEnabledRef.current = false;
      setVoiceTurnActive(false);
      setVoiceConversationEnabled(false);
    }
    if (activeThreadId) {
      try {
        const runs = await listThreadRuns(activeThreadId);
        const live = runs.find(
          (r) => r.status === "running" || r.status === "pending",
        );
        if (live) await cancelRun(activeThreadId, live.run_id);
        flash(
          live
            ? "Cancellation requested — check Runs for status."
            : "No active run found — check Runs for status.",
        );
      } catch {
        /* stream abort alone already halts the UI */
      }
    }
  };

  /**
   * Regenerate the newest answer through the Gateway's prepare route.
   *
   * The old implementation called `sendMessage(lastUser.content)`, which
   * appended a *second* copy of the question and streamed a second answer
   * under the first one — the button's promise ("generate again") is
   * replacement, not accumulation, and the duplicate prompt also changed what
   * the model saw.
   */
  const handleRegenerate = async () => {
    if (!activeThreadId) return;
    const userIndex = messages.map((m) => m.role).lastIndexOf("user");
    if (userIndex < 0) return;
    const assistantIndex = messages.findIndex(
      (m, i) => i > userIndex && m.role === "assistant",
    );
    if (assistantIndex < 0) {
      flash("There is no answer to regenerate yet.");
      return;
    }
    const assistantMessage = messages[assistantIndex];
    const userMessage = messages[userIndex];
    if (!assistantMessage || !userMessage) {
      flash("There is no answer to regenerate yet.");
      return;
    }
    const supersedeIds = messages.slice(assistantIndex).map((m) => m.id);
    try {
      const prepared = await prepareRegenerate(
        activeThreadId,
        assistantMessage.id,
      );
      if (!prepared) {
        flash("This Gateway has no regenerate endpoint, so nothing was sent.");
        return;
      }
      await sendMessage(userMessage.content, {
        replay: { prepared, supersedeIds, appendUserMessage: false },
      });
    } catch (error) {
      // Refusing is the honest outcome: silently falling back would append the
      // duplicate turn this change exists to remove.
      flash(`The answer was not regenerated: ${errMsg(error)}`);
    }
  };

  /**
   * Edit a message and re-run from it.
   *
   * `messageId` was accepted and dropped — the replacement was appended as a
   * brand-new turn after the message it was supposed to replace, so the
   * transcript showed both versions and the model read the original text. The
   * prepare route hands back the replay base with the replacement spliced in;
   * everything from the edited message on is superseded by it.
   */
  const handleEditResend = async (messageId: string, newContent: string) => {
    const replacement = newContent.trim();
    if (!replacement || !activeThreadId) return;
    const index = messages.findIndex((m) => m.id === messageId);
    if (index < 0) return;
    const supersedeIds = messages.slice(index).map((m) => m.id);
    try {
      const prepared = await prepareEditRegenerate(
        activeThreadId,
        messageId,
        replacement,
      );
      if (!prepared) {
        flash("This Gateway has no edit-replay endpoint, so nothing was sent.");
        return;
      }
      await sendMessage(replacement, {
        replay: { prepared, supersedeIds, appendUserMessage: true },
      });
    } catch (error) {
      flash(`The edit was not applied: ${errMsg(error)}`);
    }
  };

  const handleRate = async (messageId: string, rating: 1 | -1) => {
    const msg = messages.find((m) => m.id === messageId);
    if (!msg?.runId || !activeThreadId) return;
    const next = msg.rating === rating ? undefined : rating;
    try {
      if (next) await rateMessage(activeThreadId, msg.runId, next);
      setMessages((prev) =>
        prev.map((m) => (m.id === messageId ? { ...m, rating: next } : m)),
      );
      await persistLocalHistory(
        () => updateLocalMessage(activeThreadId, messageId, { rating: next }),
        "The rating is saved on the server, but its local copy could not be updated.",
      );
      if (next)
        flash(
          next === 1 ? "Thanks — rated helpful." : "Noted — rated not helpful.",
        );
    } catch {
      flash("Couldn't save your rating right now.");
    }
  };

  const handlePolish = async () => {
    if (!input.trim() || polishing) return;
    setPolishing(true);
    try {
      const { text, changed } = await polishDraft(
        input,
        activeThreadId ?? undefined,
      );
      setInput(text);
      flash(
        changed
          ? "Draft improved — review and send."
          : "Draft already looks good.",
      );
    } catch {
      flash("Couldn't polish right now — send as-is.");
    } finally {
      setPolishing(false);
    }
  };

  const handleAttach = async (files: FileList | File[]) => {
    if (files.length === 0) return;
    // Synchronous lock: two rapid drops (or a drop while a run is starting)
    // must not each create their own draft thread and server row.
    if (attachmentLockRef.current) {
      flash("An upload is already in progress — wait for it to finish.");
      return;
    }
    attachmentLockRef.current = true;
    try {
      await runAttachment(files);
    } finally {
      attachmentLockRef.current = false;
    }
  };

  const runAttachment = async (files: FileList | File[]) => {
    let threadId = activeThreadId;
    const draftScope = draftProjectScope(pendingProjectId);
    let draftLocalId: string | null = null;
    let draftServerId: string | null = null;
    if (!threadId || threadId.startsWith("local-")) {
      const localId = threadId || `local-${Date.now()}`;
      const existingDraft = threadId
        ? threads.find((thread) => thread.thread_id === threadId)
        : undefined;
      draftLocalId = localId;
      const draft: Thread = existingDraft ?? {
        thread_id: localId,
        title: `Files: ${files[0]?.name || "uploads"}`,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
        botName: activeBot?.name ?? null,
        projectId: draftScope.projectId,
      };
      await persistLocalHistory(
        () => upsertLocalThread(draft),
        "The upload chat could not be saved on this computer.",
      );
      if (!threadId) {
        setThreads((prev) => [draft, ...prev]);
        setActiveThreadId(localId);
      }
      threadId = localId;
      let serverId: string | null = null;
      try {
        serverId = await createThread(draft.title, {
          botName: activeBot?.name ?? null,
          projectId: draftScope.projectId,
          workspace: draftScope.workspace,
        });
      } catch (error) {
        flash(`Could not create a server chat, so the files were not uploaded. ${errMsg(error)}`);
        setUploading(false);
        return;
      }
      if (serverId) {
        draftServerId = serverId;
        const serverThread: Thread = { ...draft, thread_id: serverId };
        try {
          const savedMeta = await remapThreadId(localId, serverThread);
          if (savedMeta) localThreadMetaRef.current[serverId] = savedMeta;
        } catch (error) {
          flash(
            `The upload chat exists on the server, but its local id could not be remapped. ${errMsg(error)}`,
          );
        }
        setThreads((prev) =>
          prev.map((t) => (t.thread_id === localId ? serverThread : t)),
        );
        setActiveThreadId(serverId);
        setPendingProjectId(null);
        threadId = serverId;
      }
      if (!serverId) {
        flash("Could not create a server chat, so the files were not uploaded.");
        setUploading(false);
        return;
      }
    }
    setUploading(true);
    try {
      const added = await uploadFiles(threadId, files);
      flash(`${added.length} file(s) attached — mention them in your message.`);
    } catch (e) {
      const uploadError = errMsg(e);
      if (draftLocalId || draftServerId) {
        let cleanupError: string | null = null;
        if (draftServerId) {
          try {
            await deleteThread(draftServerId);
          } catch (cleanupFailure) {
            cleanupError = errMsg(cleanupFailure);
          }
        }
        if (!cleanupError) {
          try {
            if (draftLocalId) await removeLocalThread(draftLocalId);
            if (draftServerId) await removeLocalThread(draftServerId);
            setThreads((previous) =>
              previous.filter(
                (thread) =>
                  thread.thread_id !== draftLocalId &&
                  thread.thread_id !== draftServerId,
              ),
            );
            setActiveThreadId((current) =>
              current === draftLocalId || current === draftServerId
                ? null
                : current,
            );
            setMessages([]);
            setPendingProjectId(draftScope.projectId);
            flash(
              `Upload failed: ${uploadError}. The empty draft was removed.`,
            );
          } catch (localCleanupFailure) {
            cleanupError = errMsg(localCleanupFailure);
          }
        }
        if (cleanupError) {
          setPendingProjectId(draftScope.projectId);
          flash(
            `Upload failed: ${uploadError}. The empty draft could not be removed: ${cleanupError}`,
          );
        }
      } else {
        flash(`Upload failed: ${uploadError}`);
      }
    } finally {
      setUploading(false);
    }
  };

  const handleSaveGoal = async () => {
    const threadId = activeThreadId;
    if (!threadId || !goalDraft.trim()) return;
    try {
      const savedGoal = await setGoal(threadId, goalDraft.trim());
      localThreadMetaRef.current[threadId] = {
        ...(localThreadMetaRef.current[threadId] || {
          botName: null,
          goal: null,
        }),
        goal: savedGoal.goal,
      };
      await persistLocalHistory(
        () => setThreadMeta(threadId, { goal: savedGoal.goal }),
        "The goal is saved on the server, but its local copy could not be updated.",
      );
      // These values describe the visible conversation. The save still belongs
      // in the archived thread above, but must not overwrite another thread's
      // goal controls if navigation happened while the request was in flight.
      if (activeThreadIdRef.current === threadId) {
        setGoalDetails(savedGoal.goal ? savedGoal : null);
        setGoalReadError(null);
        setGoalSaveError(null);
        setGoalText(savedGoal.goal);
        setGoalEditing(false);
        setGoalDetailsOpen(false);
      }
      flash(savedGoal.goal
        ? "Goal saved — automatic continuation follows the configured turn budget and runtime availability."
        : "The Gateway accepted the request but reported no active goal; no goal is shown.");
    } catch (error) {
      if (activeThreadIdRef.current === threadId) setGoalSaveError(errMsg(error));
      flash(`Couldn't save the goal: ${errMsg(error)}`);
    }
  };

  const handleClearGoal = async () => {
    const threadId = activeThreadId;
    if (!threadId) return;
    try {
      await clearGoal(threadId);
      localThreadMetaRef.current[threadId] = {
        ...(localThreadMetaRef.current[threadId] || {
          botName: null,
          goal: null,
        }),
        goal: null,
      };
      await persistLocalHistory(
        () => setThreadMeta(threadId, { goal: null }),
        "The goal was cleared on the server, but its local copy could not be updated.",
      );
      if (activeThreadIdRef.current === threadId) {
        setGoalText(null);
        setGoalDetails(null);
        setGoalReadError(null);
        setGoalSaveError(null);
        setGoalEditing(false);
        setGoalDetailsOpen(false);
      }
    } catch (error) {
      flash(`Couldn't clear the goal: ${errMsg(error)}`);
    }
  };

  const handleCompact = async () => {
    if (!activeThreadId) return;
    if (
      !window.confirm(
        "Summarize older messages to free context? Recent messages stay intact.",
      )
    )
      return;
    try {
      const summary = await compactThread(activeThreadId);
      flash(summary.slice(0, 200));
      const history = await fetchThreadHistoryResult(activeThreadId);
      if (!history.ok) throw new Error(history.error);
      setMessages(history.value);
      await setLocalMessages(activeThreadId, history.value);
      setUsage(await fetchTokenUsage(activeThreadId));
    } catch {
      flash("Compaction isn't available right now.");
    }
  };

  const openThread = (id: string) => {
    stopVoiceForNavigation();
    // An explicit navigation re-probes a thread this session saw 404: the
    // server may have restored it, and a remembered verdict must not hide a
    // real conversation.
    threadReads.forget(id);
    // A project picked for an unsent draft does not carry over to the thread
    // that is actually opened; the thread's own server project is the truth.
    setPendingProjectId(null);
    // Keep the bot space in sync: opening another bot's chat switches scope to it.
    const t = threads.find((x) => x.thread_id === id);
    const owner = t ? threadOwner(t) : null;
    if (owner) {
      setActiveBot(bots.find((x) => x.name === owner) || null);
    } else {
      setActiveBot(null);
    }
    setActiveThreadId(id);
    setView("chat");
  };

  const handleViewChange = (nextView: WorkspaceView) => {
    if (nextView !== "chat") stopVoiceForNavigation();
    setView(nextView);
  };

  const handleExportHistory = async () => {
    try {
      const blob = new Blob([await exportStoreJson()], {
        type: "application/json",
      });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = `alpha-history-${new Date().toISOString().slice(0, 10)}.json`;
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(a.href), 5000);
      flash(
        "Complete local history downloaded — keep it safe or move it to another browser.",
      );
    } catch (error) {
      flash(`Couldn't export history. ${errMsg(error)}`);
    }
  };

  const handleImportHistory = async (f: File): Promise<string> => {
    const text = await f.text();
    const { threads: tCount, messages: mCount } = await importStoreJson(text);
    const threadResult = await fetchThreadsResult();
    if (!threadResult.ok) {
      flash(
        `Imported ${tCount} chats and ${mCount} messages, but server history could not be re-read. ${threadResult.error}`,
      );
      return `Imported ${tCount} chats and ${mCount} messages. Server refresh is unavailable.`;
    }
    setServerHistoryError(null);
    const { visible, notes } = await hideConfirmedEmptyDrafts(
      threadResult.value,
    );
    if (threadResult.incomplete)
      flash(
        `Chat list is incomplete — ${threadResult.incomplete}. Showing what loaded.`,
      );
    else if (notes.length > 0) {
      const firstNote = notes[0];
      if (firstNote !== undefined) flash(firstNote);
    }
    const merged = await mergeThreads(visible);
    setThreads(merged);
    return `Imported ${tCount} chats and ${mCount} messages.`;
  };

  const lastAssistantId = [...messages]
    .reverse()
    .find((m) => m.role === "assistant")?.id;
  const selectedModelName =
    selectedModel === "default"
      ? "Default (auto-routed)"
      : models.find((m) => m.id === selectedModel)?.name || "Unknown model";
  // Unread is a measured total only if the roster read asked for it: a row
  // without `unread_count` means "not projected", and mixing an unknown row
  // into a sum would invent a number. `null` (unknown) hides the badge instead
  // of showing one.
  const unreadCount =
    bots.length > 0 && bots.every((bot) => typeof bot.unread_count === "number")
      ? bots.reduce((total, bot) => total + (bot.unread_count ?? 0), 0)
      : null;

  // One inspector, five tabs. Every panel is the exact surface the old header
  // switcher or one of the two right asides rendered - moved, not rebuilt.
  const chatInspector = (
    <ChatInspectorColumn
      inspectorVisible={inspectorVisible}
      activeContextTab={activeContextTab}
      selectInspectorTab={selectInspectorTab}
      closeInspector={closeInspector}
      activeProject={activeProject}
      activeBot={activeBot}
      projects={projects}
      setView={setView}
      openThread={openThread}
      activeProjectId={activeProjectId}
      handleNewChat={handleNewChat}
      handlePickProject={handlePickProject}
      openProjectDetails={openProjectDetails}
      activeThreadId={activeThreadId}
      bots={bots}
      workspaceContent={workspaceContent}
      isLoading={isLoading}
      closeWorkspace={closeWorkspace}
    />
  );

  return (
    <div className="flex flex-col h-screen w-screen overflow-hidden bg-background">
      {/* The first tab stop: jump over the top bar and the navigation layers
          straight into the content. Uses the shared `.skip-link` treatment in
          globals.css, which until now had no rendered user. */}
      <a href="#chat-main-content" className="skip-link">
        Skip to main content
      </a>
      {/* ── Global Top Bar (Phoenix AI Agent Workspace, Ctrl+K Search, Notifications, Settings, User) ── */}
      <WorkspaceTopBar
        onOpenSearch={() => setOmnisearchOpen(true)}
        onOpenSettings={() => setView("settings")}
        onOpenView={(v: any) => setView(v)}
        gatewayOk={gatewayOk}
        searchShortcutEnabled={!shellV2}
        userInitials={operator.name ? operator.initials : null}
        userName={operator.name}
        unreadCount={unreadCount}
      />

      {/* ── Omnisearch Command Palette (Ctrl+K) ── */}
      <OmnisearchModal
        isOpen={omnisearchOpen}
        onClose={() => setOmnisearchOpen(false)}
        bots={bots}
        projects={projects}
        threads={threads}
        onSelectBot={rememberBot}
        onSelectProject={(id) => void handlePickProject(id)}
        onSelectThread={(id) => openThread(id)}
        onNewConversation={() => {
          handleNewChat();
        }}
        onNewProject={() => {
          setView("projects");
        }}
        onOpenSettings={() => setView("settings")}
      />

      {/* ── Keyboard shortcut legend (?) ── */}
      <ShortcutLegend
        open={shortcutLegendOpen}
        onClose={() => setShortcutLegendOpen(false)}
      />

      {/* ui.shell_v2: the command palette host; off leaves the classic shell. */}
      {shellV2 && <CommandPaletteHost onOpenView={handleViewChange} />}

      <div className="relative flex flex-1 overflow-hidden min-h-0">
        {shellV2 && (
          <AppRail
            activeView={view}
            onOpen={handleViewChange}
            collapsed={railCollapsed}
            onToggleCollapse={toggleRail}
            badge={{ bots: bots.length, projects: projects.length }}
            footer={
              <WorkspaceVitals compact onOpenVitals={() => setView("vitals")} />
            }
          />
        )}
        {view === "chat" && (
          <ThreadSidebar
            roster
            threads={
              activeBot
                ? threads.filter((t) => threadOwner(t) === activeBot.name)
                : threads
            }
            threadsLoading={threadsLoading}
            threadsError={serverHistoryError}
            activeThreadId={activeThreadId}
            scopeLabel={
              activeBot ? activeBot.display_name || activeBot.name : null
            }
            scopeAvatar={activeBot?.avatar || ""}
            ownerLabel={(t) => {
              const o = threadOwner(t);
              if (!o) return null;
              return bots.find((b) => b.name === o)?.display_name || o;
            }}
            bots={bots}
            activeBot={activeBot}
            projects={projects}
            activeProjectId={activeProjectId}
            onSelectBot={rememberBot}
            onSelectThread={(id) => {
              openThread(id);
            }}
            onNewChat={() => handleNewChat()}
            onNewConversation={(projectId) => handleNewChat(projectId)}
            onPickProject={(projectId) => {
              void handlePickProject(projectId);
            }}
            onOpenView={(target) => setView(target)}
            onOpenProjectBoard={openProjectBoard}
            onThreadsChanged={() => {
              void reloadThreads().catch((error) =>
                flash(`Could not refresh chat history. ${errMsg(error)}`),
              );
            }}
            onBranchOpened={(id) => {
              stopVoiceForNavigation();
              void reloadThreads(id).catch((error) =>
                flash(`Could not open the branched chat. ${errMsg(error)}`),
              );
            }}
            onExportHistory={handleExportHistory}
            onImportHistory={handleImportHistory}
            serverOnline={gatewayOk === true && serverHistoryError === null}
            onOpenSettings={() => setView("settings")}
            onOpenProjectDetails={openProjectDetails}
            onProjectsChanged={async () => {
              setProjects(await listProjects());
            }}
          />
        )}

        <main
          id="chat-main-content"
          tabIndex={-1}
          className="flex-1 flex flex-col h-full overflow-hidden min-w-0"
        >
          {/* Workspace navigation for non-chat views */}
          {view !== "chat" && (
            <WorkspaceNavHeader
              railMode={shellV2}
              view={view}
              handleViewChange={handleViewChange}
              bots={bots}
              projects={projects}
              setView={setView}
              selectedModelName={selectedModelName}
              freeProviders={freeProviders}
              freeNote={freeNote}
              freeTone={freeTone}
              freeRefreshing={freeRefreshing}
              refreshFreeCatalog={refreshFreeCatalog}
              freeReadError={freeReadError}
              freeSelectionMethod={freeSelectionMethod}
              freeDisclaimer={freeDisclaimer}
            />
          )}

          {/* Chat header: identity, project, status and actions. The context
              tab row lives in the inspector now. */}
          {view === "chat" && (
            <ChatHeader
              bot={activeBot}
              bots={bots}
              project={activeProject}
              projectKnown={!activeProjectId || activeProject !== null}
              thread={
                threads.find((thread) => thread.thread_id === activeThreadId) ??
                null
              }
              threads={threads}
              projects={projects}
              projectThreadCount={activeProjectThreadCount}
              onSwitchProject={(id) => void handlePickProject(id)}
              onSelectBot={rememberBot}
              onSelectThread={(id) => openThread(id)}
              onNewConversation={(projectId) => handleNewChat(projectId)}
              onNewProject={() => setView("projects")}
              onOpenView={(target) => setView(target)}
              onOpenProjectDetails={openProjectDetails}
              onTabChange={selectInspectorTab}
              onToggleInspector={toggleInspector}
              inspectorOpen={inspectorVisible}
              inspectorBadge={inspectorBadge}
            />
          )}

          {/*
          One outage, one banner. When the Gateway probe has failed
          (`gatewayOk === false`), the server-history read failed
          *because* the Gateway is down — that is a single cause,
          not a second independent failure. Rendering the amber
          history banner too showed two disagreeing alerts with two
          separate dismiss buttons for the same outage, and
          dismissing the red one left the amber one implying a
          partial problem. The amber banner therefore speaks only
          when the Gateway answered but the history route still
          failed — a genuinely distinct failure that deserves its
          own Retry. `serverHistoryError` itself is never cleared
          here: it is the reason the local list is showing, and it
          re-renders the amber banner the moment the Gateway
          answers again.
        */}
          {gatewayOk === false && !offlineDismissed && (
            <div className="shrink-0 px-4 pt-2">
              {/* An interruption: `role="alert"` so a screen reader is told now,
                not on the next focus move. */}
              <div
                role="alert"
                className="max-w-4xl mx-auto flex items-center gap-2.5 rounded-xl border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs"
              >
                <span
                  className="size-2 rounded-full bg-destructive motion-safe:animate-pulse motion-reduce:animate-none shrink-0"
                  aria-hidden="true"
                />
                <span className="flex-1 min-w-0">
                  <strong>Backend not connected.</strong>{" "}
                  <span className="text-muted-foreground">
                    Chats stay in this browser until the Gateway runs — the
                    conversation list below is the complete local copy, not a
                    confirmed empty history. Start it with{" "}
                    <code className="font-mono">.\start.ps1</code>, then
                    refresh.
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => setView("system")}
                  className="px-2.5 py-1 rounded-lg bg-destructive text-destructive-foreground text-[11px] font-semibold shrink-0"
                >
                  Diagnose
                </button>
                <button
                  type="button"
                  onClick={() => setOfflineDismissed(true)}
                  className="px-2 py-1 rounded-lg text-[11px] text-muted-foreground hover:text-foreground shrink-0"
                  aria-label="Dismiss offline warning"
                >
                  Dismiss
                </button>
              </div>
            </div>
          )}

          {serverHistoryError && view === "chat" && gatewayOk !== false && (
            <div className="shrink-0 px-4 pt-2">
              <div
                role="alert"
                className="max-w-4xl mx-auto flex items-start gap-2.5 rounded-xl border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs"
              >
                <span
                  className="size-2 rounded-full bg-amber-500 shrink-0 mt-1"
                  aria-hidden="true"
                />
                <span className="flex-1 min-w-0">
                  <strong>Server conversation list unavailable.</strong>{" "}
                  <span className="text-muted-foreground">
                    {serverHistoryError} — you are seeing the bounded local copy
                    saved on this computer, not a confirmed empty history.
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() =>
                    void reloadThreads().catch((error) =>
                      flash(`Could not refresh chat history. ${errMsg(error)}`),
                    )
                  }
                  className="px-2.5 py-1 rounded-lg border border-amber-500/40 text-[11px] font-semibold shrink-0"
                >
                  Retry
                </button>
                <button
                  type="button"
                  onClick={() => setServerHistoryError(null)}
                  className="px-2 py-1 rounded-lg text-[11px] text-muted-foreground hover:text-foreground shrink-0"
                  aria-label="Dismiss server history warning"
                >
                  Dismiss
                </button>
              </div>
            </div>
          )}

          {bootstrapErrors.length > 0 && (
            <div className="shrink-0 px-4 pt-2">
              <div role="alert" className="max-w-4xl mx-auto rounded-xl border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs">
                <strong>Some workspace surfaces could not be read.</strong>{" "}
                <span className="text-muted-foreground">
                  {bootstrapErrors.join(" · ")} — other surfaces loaded normally.
                </span>
                <button
                  type="button"
                  onClick={() => setBootstrapErrors([])}
                  className="ml-2 px-2 py-1 rounded-lg text-[11px] text-muted-foreground hover:text-foreground"
                  aria-label="Dismiss surface warnings"
                >
                  Dismiss
                </button>
              </div>
            </div>
          )}

          {notice && (
            <div className="shrink-0 px-4 pt-2">
              {/* Transient by design, so `status` (polite) rather than `alert`
                (interruptive): it reports a completed action, not a failure. */}
              <div
                role="status"
                aria-live="polite"
                className="max-w-4xl mx-auto rounded-xl border border-primary/30 bg-primary/5 px-3 py-2 text-xs"
              >
                {notice}
              </div>
            </div>
          )}

          <ErrorBoundary resetKey={view} label={view}>
            <WorkspaceSections
              view={view}
              setView={setView}
              bots={bots}
              botsTab={botsTab}
              setBotsTab={setBotsTab}
              agentsWorkspaceV2={agentsWorkspaceV2}
              setAgentsWorkspaceMode={setAgentsWorkspaceMode}
              refreshBots={refreshBots}
              openEmployeeBot={openEmployeeBot}
              activeBot={activeBot}
              botsLoading={botsLoading}
              botsError={botsError}
              setInspectedBot={setInspectedBot}
              handleChatWithBot={handleChatWithBot}
              activeThreadId={activeThreadId}
              roomOpenRequest={roomOpenRequest}
              setRoomOpenRequest={setRoomOpenRequest}
              openProjectDetails={openProjectDetails}
              handleViewChange={handleViewChange}
              projectBoardRequest={projectBoardRequest}
              setProjectBoardRequest={setProjectBoardRequest}
              boardAssigneeRequest={boardAssigneeRequest}
              setBoardAssigneeRequest={setBoardAssigneeRequest}
              openProjectBoard={openProjectBoard}
              openRoomDetail={openRoomDetail}
              companyOpenRequest={companyOpenRequest}
              setCompanyOpenRequest={setCompanyOpenRequest}
              openThread={openThread}
              threads={threads}
              setFocusedProjectId={setFocusedProjectId}
              projectDetailRequest={projectDetailRequest}
              setProjectDetailRequest={setProjectDetailRequest}
              openCompany={openCompany}
              reloadThreads={reloadThreads}
              flash={flash}
              initialRunId={initialRunId}
              features={features}
              focusedProjectId={focusedProjectId}
              settingsInitialTab={settingsInitialTab}
              selectedModel={selectedModel}
              setSelectedModel={setSelectedModel}
              setReasoningEffort={setReasoningEffort}
              reasoningEffort={reasoningEffort}
              models={models}
              persistComposerPreference={persistComposerPreference}
              setModels={setModels}
              renderChatColumn={() => (
              <div
                className={
                  activeContextTab === "files" ||
                  activeContextTab === "tasks" ||
                  activeContextTab === "knowledge" ||
                  view === "chat"
                    ? "flex-1 flex overflow-hidden min-h-0"
                    : "hidden"
                }
              >
                {view !== "chat" && activeContextTab === "files" ? (
                  <Suspense fallback={<SectionFallback />}>
                    <RegistrySection id="files" threadId={activeThreadId} />
                  </Suspense>
                ) : view !== "chat" && activeContextTab === "tasks" ? (
                  <Suspense fallback={<SectionFallback />}>
                    <RegistrySection id="kanban"
                      bots={bots.map((b) => ({
                        name: b.name,
                        display_name: b.display_name || b.name,
                        avatar: b.avatar,
                      }))}
                      onOpenProjectDetails={openProjectDetails}
                    />
                  </Suspense>
                ) : view !== "chat" && activeContextTab === "knowledge" ? (
                  <Suspense fallback={<SectionFallback />}>
                    <RegistrySection id="memory" />
                  </Suspense>
                ) : view === "chat" ? (
                  /* The chat column renders ONLY in the chat view.
                   *
                   * This branch was the bare `else` of the `activeContextTab`
                   * chain, and `activeContextTab` is chat-scoped state, so for any
                   * view whose id is not one of `files` / `tasks` / `knowledge` it
                   * fell through to `else` and drew the transcript viewport, the
                   * empty-state hero and the composer — in a view that had already
                   * rendered its own section from its own `{view === X ? … : null}`
                   * block above.
                   *
                   * The damage was structural, not cosmetic. `<main>` is
                   * `flex flex-col h-full overflow-hidden`, so the section and a
                   * `flex-1` transcript competed for one screen and the section was
                   * clipped. Measured on Overview: the atlas was cut through the
                   * middle of its first card row, with the chat hero and a complete
                   * composer drawn underneath it. Every non-chat tab was affected
                   * and chat looked correct, which is why it read as a per-section
                   * styling bug rather than a layout one.
                   *
                   * The three sibling alternatives stay ungated because those tabs
                   * are reachable both as their own workspace view and as a chat
                   * sub-tab; `view === "chat"` would have made the latter
                   * unreachable. */
                  <div className="flex-1 flex flex-col h-full overflow-hidden min-w-0">
                    {/* Active-bot banner */}
                    {activeBot && (
                      <div className="shrink-0 px-4 pt-3">
                        <div className="max-w-4xl mx-auto flex items-center gap-2.5 rounded-xl border border-primary/30 bg-primary/5 px-3 py-2 text-xs">
                          <div className="size-7 rounded-lg bg-primary/10 flex items-center justify-center font-bold overflow-hidden shrink-0">
                            {activeBot.avatar ||
                              (activeBot.display_name || activeBot.name)
                                .slice(0, 2)
                                .toUpperCase()}
                          </div>
                          {/* Name only. The role used to be printed inline here
                              AND in the empty-state sentence below, so the same
                              "System Architect & Technical Lead" appeared twice
                              in one viewport. It now lives on hover, where a
                              reader who wants it can get it without it costing
                              every reader a line of width. */}
                          <strong
                            title={activeBot.role || undefined}
                            className="min-w-0 truncate"
                          >
                            {activeBot.display_name || activeBot.name}
                          </strong>
                          <button
                            type="button"
                            onClick={() => rememberBot(null)}
                            className="ml-auto text-[11px] font-medium text-muted-foreground hover:text-foreground px-2 py-1 rounded-lg hover:bg-muted shrink-0"
                          >
                            Use default
                          </button>
                        </div>
                      </div>
                    )}

                    <ConversationGoalPanel
                      threadId={activeThreadId && !activeThreadId.startsWith("local-") && !activeThreadId.startsWith("new-") ? activeThreadId : null}
                      goal={goal}
                      details={goalDetails}
                      readError={goalReadError}
                      saveError={goalSaveError}
                      loading={goalLoading}
                      editing={goalEditing}
                      detailsOpen={goalDetailsOpen}
                      draft={goalDraft}
                      onDraftChange={(value) => { setGoalDraft(value); setGoalSaveError(null); }}
                      onEditingChange={setGoalEditing}
                      onDetailsOpenChange={setGoalDetailsOpen}
                      onSaveErrorClear={() => setGoalSaveError(null)}
                      onSave={handleSaveGoal}
                      onClear={handleClearGoal}
                    />

                    {/* Messages Viewport.

                The scroller is `flex-1`, so it always fills the space between
                the header and the composer. Its children were laid out from the
                top, which meant a two-line answer left a screenful of blank
                between the last message and the composer — measured at 235px of
                scroller holding 251px of content at a 700px viewport, i.e. the
                region grows with the window rather than with the conversation.

                The fix is to bottom-anchor the content instead of deleting the
                space: an inner `min-h-full flex flex-col justify-end` grows with
                the conversation, and `justify-end` has no effect once the
                content is taller than the scroller, so scrolling a long
                transcript is unchanged. `space-y-4` became the inner wrapper's
                `gap-4` because `space-y` on a flex column adds top margins that
                a bottom-anchored layout would render as leading blank. */}
                    {/* `role="log"` + polite live region: without it a screen reader
                gets the transcript as inert markup and hears nothing when an
                answer arrives. It is a focusable region too, so the scroller can
                be driven from the keyboard (WCAG 2.1.1) — which also makes the
                "I scrolled up" state reachable without a pointer, and that state
                is what disarms auto-follow below. */}
                    <div
                      data-lion-pet-keepout=""
                      className="flex-1 overflow-y-auto px-4 py-6"
                      ref={transcriptRef}
                      onScroll={handleTranscriptScroll}
                      role="log"
                      aria-live="polite"
                      aria-relevant="additions"
                      aria-label="Conversation transcript"
                    >
                      <div className="min-h-full flex flex-col justify-end gap-4">
                        {messages.length === 0 ? (
                          <div
                            className="h-full flex flex-col items-center justify-center text-center max-w-2xl mx-auto space-y-4 w-full px-2"
                            aria-label={branding.name}
                          >
                            {/* No wordmark here any more. The landing below draws
                                the agent's own avatar directly beneath it, so the
                                product logo stacked on top of the specialist's face
                                was two identities for one empty screen — and the
                                wordmark repeats what the sidebar rail and browser
                                tab already say. The container keeps `aria-label`,
                                so this region is still named for assistive tech. */}
                            <div className="w-full pt-1">
                              <ChatShellEmptyState
                                botName={
                                  activeBot
                                    ? activeBot.display_name || activeBot.name
                                    : null
                                }
                                {...(activeBot?.role !== undefined ? { botRole: activeBot.role } : {})}
                                {...(activeBot?.avatar !== undefined ? { botAvatar: activeBot.avatar } : {})}
                                projectId={activeProjectId}
                                projectName={
                                  projects.find((p) => p.id === activeProjectId)
                                    ?.name ?? null
                                }
                                userName={operator.name}
                                returning={threads.length > 0}
                                compact={activeThreadId !== null}
                                onPickStarter={handlePickStarter}
                                onReviewProject={openInspector}
                              />
                            </div>
                          </div>
                        ) : (
                          <>
                            {windowStart > 0 && (
                              <div className="flex justify-center">
                                <Btn
                                  variant="ghost"
                                  onClick={() =>
                                    setWindowState({
                                      threadId: activeThreadId,
                                      start: revealEarlier(windowStart),
                                      pinned: true,
                                    })
                                  }
                                >
                                  {earlierLabel(windowStart)}
                                </Btn>
                              </div>
                            )}
                            {messages.slice(windowStart).map((msg) => (
                              <MessageItem
                                key={msg.id}
                                message={msg}
                                onRate={handleRate}
                                onRegenerate={handleRegenerate}
                                showRegenerate={
                                  msg.id === lastAssistantId &&
                                  msg.role === "assistant"
                                }
                                regenerating={isLoading}
                                onEdit={handleEditResend}
                                streaming={
                                  isLoading &&
                                  msg.role === "assistant" &&
                                  msg.id === lastAssistantId
                                }
                                searchHit={searchCurrent?.messageId === msg.id}
                                threadId={activeThreadId}
                              />
                            ))}
                          </>
                        )}

                        {requestError &&
                          requestError.threadId === activeThreadId && (
                            <div className="max-w-4xl mx-auto space-y-2">
                              <div role="alert">
                                {requestError.approvalId ? (
                                  <div className="rounded-xl border border-amber-500/40 bg-amber-500/5 p-3 text-xs" data-approval-pause={requestError.approvalId}>
                                    <p>{requestError.message}</p>
                                    <a className="mt-2 inline-block font-semibold text-primary hover:underline"
                                      href={`/?view=utilities&approval=${encodeURIComponent(requestError.approvalId)}`}>
                                      Review approval
                                    </a>
                                  </div>
                                ) : <ErrorBox
                                  message={requestError.message}
                                  onRetry={
                                    !isLoading
                                      ? () =>
                                          sendMessage(
                                            input.trim()
                                              ? input
                                              : requestError.draft,
                                          )
                                      : undefined
                                  }
                                />}
                              </div>
                              {requestError.partial && (
                                <div className="rounded-xl border border-destructive/40 p-3 text-xs">
                                  <p className="font-semibold mb-2">
                                    Incomplete response —{" "}
                                    {requestError.partialArchived
                                      ? "kept in local history"
                                      : "local archive write failed"}
                                  </p>
                                  <pre className="whitespace-pre-wrap break-words font-sans">
                                    {requestError.partial}
                                  </pre>
                                </div>
                              )}
                              {requestError.partialTools && requestError.partialTools.length > 0 && (
                                <div className="rounded-xl border border-destructive/40 p-3 text-xs">
                                  <p className="font-semibold">Tool evidence from the incomplete run</p>
                                  <AgentToolBlocks toolCalls={requestError.partialTools} live={false} />
                                </div>
                              )}
                            </div>
                          )}

                        {isLoading && activity && (
                          <div className="max-w-4xl mx-auto">
                            <ActivityStatus
                              state={activity}
                              elapsedMs={elapsedMs}
                              silence={silence}
                              reconnect={streamReconnect}
                              {...(activeThreadId
                                ? {
                                    onReloadHistory: () =>
                                      setHistoryReloadToken((token) => token + 1),
                                  }
                                : {})}
                              actor={
                                activeBot
                                  ? activeBot.display_name || activeBot.name
                                  : branding.assistantLabel
                              }
                            />
                          </div>
                        )}

                        {/* The agent's own report on connectivity, in the transcript it
                    belongs to. It is deliberately NOT gated on isLoading: a run
                    that parked on a dead link is terminal from the run's point of
                    view, so a loading-only mount would make the one moment the
                    user most needs to see it — the wait that is happening now —
                    the one moment it is hidden. A settled outage is part of this
                    conversation's history, which is why it renders after a
                    reload too, and why this reads a durable timeline rather than
                    a live stream.

                    `local-*` threads are browser-only archive rows with no server
                    id, so a park could never have been recorded for them; polling
                    one would just be a guaranteed 404 on every tick. */}
                        {networkWaitThreadId && (
                          <div className="max-w-4xl mx-auto">
                            <NetworkWaitBubbles threadId={networkWaitThreadId} />
                          </div>
                        )}

                        {/* The agent's own plan, live. It sits ABOVE the transcript because a plan is
                    read while the run is happening, not after: the user is
                    watching to see what is left. The task receipt below stays
                    where it is because it is read afterwards. */}
                        {livePlan.reportedAtAll && (
                          <div className="max-w-4xl mx-auto">
                            <TaskList
                              todos={livePlan.items}
                              progress={livePlan.progress}
                              reported={livePlan.reported}
                              truncated={livePlan.truncated}
                              reportedAtAll={livePlan.reportedAtAll}
                              variant="panel"
                              title={
                                isLoading
                                  ? "Working through this"
                                  : "Plan for this answer"
                              }
                            />
                          </div>
                        )}

                        {/* Subagent progress survives the run that produced it, so the
                    answer lands next to the receipt of the work behind it,
                    and only the next prompt clears it. A wave of two or
                    more concurrent delegations gets the swarm board first —
                    the parallel overview — with the per-task rows beneath. */}
                        {subagentTasks.length >= 2 && (
                          <div className="max-w-4xl mx-auto">
                            <SwarmBoard tasks={subagentTasks} />
                          </div>
                        )}
                        {/* Nested delegation renders as the tree the run
                    reported — an edge only between task ids this stream saw,
                    an unseen or missing parent at the top level. A flat run
                    keeps the ordinary card list. */}
                        {subagentTasks.length > 0 && hasDelegationNesting(subagentTasks) ? (
                          <div className="max-w-4xl mx-auto">
                            <DelegationGraph tasks={subagentTasks} />
                          </div>
                        ) : (
                          subagentTasks.length > 0 && (
                            <div className="max-w-4xl mx-auto">
                              <SubagentList tasks={subagentTasks} />
                            </div>
                          )
                        )}
                        {/* Coordinator swarms run in the Gateway's swarm runtime,
                    not as in-turn delegation, so no stream event describes
                    them. The pinned board is a read-only monitor docked above
                    the composer now (see the footer), opened on demand from the
                    run card so an idle conversation never renders it. */}
                        <ThreadBatchRunBoard
                          threadId={networkWaitThreadId}
                          onOpenTeamOps={() => handleViewChange("team")}
                        />
                        {/* The "Latest" pill: sticky to the scroller's bottom edge,
                    visible only while auto-follow is disarmed. One click
                    re-arms following and jumps to the live tail. */}
                        {scrolledUp && messages.length > 0 && (
                          <div className="sticky bottom-2 z-10 flex justify-center pointer-events-none">
                            <button
                              type="button"
                              onClick={jumpToLatest}
                              className="pointer-events-auto inline-flex items-center gap-1.5 rounded-full border border-primary/40 bg-card px-3 py-1.5 text-[11px] font-medium text-primary shadow-lg elev-2 hover:bg-primary/10 motion-safe:transition-colors motion-reduce:transition-none"
                              title="Jump to the latest message and resume auto-follow"
                            >
                              ↓ Latest
                              {isLoading && (
                                <span
                                  className="size-1.5 motion-safe:animate-pulse motion-reduce:animate-none rounded-full bg-primary"
                                  aria-hidden="true"
                                />
                              )}
                            </button>
                          </div>
                        )}
                        <div ref={messagesEndRef} />
                      </div>
                    </div>

                    {/* Transcript search bar, pinned above the composer. */}
                    {searchOpen && messages.length > 0 && (
                      <div className="shrink-0 px-3 pb-1">
                        <TranscriptSearch
                          open={searchOpen}
                          query={searchQuery}
                          onQuery={setSearchQuery}
                          matches={searchMatches}
                          current={searchCurrentIndex}
                          onStep={stepSearch}
                          onClose={closeSearch}
                        />
                      </div>
                    )}

                    {/* Follow-up suggestions */}
                    {suggestions.length > 0 && !isLoading && (
                      <div className="shrink-0 px-3 pb-1">
                        <div className="max-w-4xl mx-auto flex gap-1.5 flex-wrap">
                          {suggestions.map((s, i) => (
                            <button
                              key={i}
                              type="button"
                              onClick={() => sendMessage(s)}
                              className="text-[11px] px-2.5 py-1.5 rounded-full border border-border/70 text-muted-foreground hover:text-foreground hover:border-primary/40 motion-safe:transition-colors motion-reduce:transition-none text-left"
                            >
                              {s}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {/* Context toolbar */}
                    {activeThreadId && (
                      <div className="shrink-0 px-3 pb-1">
                        <div className="max-w-4xl mx-auto flex items-center gap-2 text-[11px] text-muted-foreground">
                          {usage && (
                            <span
                              className="font-mono"
                              title="Tokens used in this conversation"
                            >
                              {usage.totalTokens > 0
                                ? `${(usage.totalTokens / 1000).toFixed(1)}k tokens`
                                : "fresh context"}
                              {usage.contextPercent !== null
                                ? ` • ${usage.contextPercent}% of window`
                                : ""}
                            </span>
                          )}
                          <span className="flex-1" />
                          <button
                            type="button"
                            onClick={handleCompact}
                            className="inline-flex items-center gap-1 hover:text-foreground px-1.5 py-1 rounded-lg hover:bg-muted"
                            title="Summarize older messages to free context"
                          >
                            <Shrink className="size-3.5" /> Compact context
                          </button>
                          <button
                            type="button"
                            onClick={() => setPlanMode((v) => !v)}
                            title={
                              planMode
                                ? "Plan mode ON: the agent plans complex work with checklists before acting"
                                : "Turn on plan mode for careful multi-step work"
                            }
                            className={`inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-muted ${planMode ? "text-primary font-semibold" : ""}`}
                            aria-pressed={planMode}
                          >
                            <ClipboardList className="size-3.5" /> Plan{" "}
                            {planMode ? "on" : "off"}
                          </button>
                          {/* This toggle is a per-session client switch, not the
                      server setting. The server owns the capability, so when it
                      reports "off" the control is disabled with the reason
                      rather than letting the operator flip a switch that cannot
                      do anything; when the read failed it says "unknown"
                      instead of implying "off". */}
                          <button
                            type="button"
                            onClick={() => setSuggestionsOn((v) => !v)}
                            disabled={suggestionsServerState !== true}
                            aria-pressed={suggestionsOn}
                            className="hover:text-foreground px-1.5 py-1 rounded-lg hover:bg-muted disabled:opacity-60 disabled:cursor-not-allowed"
                            title={
                              suggestionsServerState === false
                                ? "Follow-up suggestions are disabled by the Gateway (suggestions.enabled in config.yaml)."
                                : suggestionsServerState === null
                                  ? "The Gateway did not report whether suggestions are enabled."
                                  : "Toggle follow-up question suggestions for this session"
                            }
                          >
                            {suggestionsServerState === null
                              ? "Follow-up suggestions unavailable"
                              : suggestionsServerState === false
                                ? "Follow-up suggestions off (server)"
                                : suggestionsOn
                                  ? "Follow-up suggestions on"
                                  : "Follow-up suggestions off"}
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              searchOpen ? closeSearch() : setSearchOpen(true)
                            }
                            disabled={messages.length === 0}
                            aria-pressed={searchOpen}
                            title="Search this conversation (Ctrl+F)"
                            className={`inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-muted disabled:opacity-40 ${searchOpen ? "text-primary font-semibold" : ""}`}
                          >
                            <Search className="size-3.5" /> Search
                          </button>
                          <button
                            type="button"
                            onClick={copyTranscript}
                            disabled={messages.length === 0}
                            title={
                              exported
                                ? "Copied"
                                : "Copy conversation as Markdown"
                            }
                            className="inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-muted hover:text-foreground disabled:opacity-40"
                          >
                            {exported ? (
                              <Check className="size-3.5 text-emerald-500" />
                            ) : (
                              <Copy className="size-3.5" />
                            )}{" "}
                            Copy chat
                          </button>
                          <button
                            type="button"
                            onClick={downloadTranscript}
                            disabled={messages.length === 0}
                            title={
                              exported
                                ? "Downloaded"
                                : "Download conversation as Markdown (.md)"
                            }
                            className="inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-muted hover:text-foreground disabled:opacity-40"
                          >
                            {exported ? (
                              <Check className="size-3.5 text-emerald-500" />
                            ) : (
                              <FileDown className="size-3.5" />
                            )}{" "}
                            Export
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              inspectorVisible && activeContextTab === "agent"
                                ? closeWorkspace()
                                : openWorkspace()
                            }
                            aria-pressed={
                              inspectorVisible && activeContextTab === "agent"
                            }
                            title={
                              workspaceContent.total > 0
                                ? `Agent workspace (${workspaceContent.total} items)`
                                : "Agent workspace — files, commands, pages, artifacts"
                            }
                            className={`inline-flex items-center gap-1 px-1.5 py-1 rounded-lg hover:bg-muted hover:text-foreground ${inspectorVisible && activeContextTab === "agent" ? "text-primary font-semibold" : ""}`}
                          >
                            <PanelRight className="size-3.5" /> Workspace
                            {workspaceContent.total > 0 && (
                              <span className="rounded-full bg-primary/10 px-1 py-px font-mono text-[11px] tabular-nums text-primary">
                                {workspaceContent.total}
                              </span>
                            )}
                          </button>
                        </div>
                      </div>
                    )}

                    <ComposerFooter
                      pinnedSwarmId={pinnedSwarmId}
                      swarmBoardOpen={swarmBoardOpen}
                      setOpenSwarmBoardFor={setOpenSwarmBoardFor}
                      handleViewChange={handleViewChange}
                      swarmModeEnabled={swarmModeEnabled}
                      input={input}
                      swarmMode={swarmMode}
                      swarmConcurrency={swarmConcurrency}
                      activeProject={activeProject}
                      activeProjectId={activeProjectId}
                      openProjectDetails={openProjectDetails}
                      activeBot={activeBot}
                      setInput={setInput}
                      handleSubmit={handleSubmit}
                      handleStop={handleStop}
                      isLoading={isLoading}
                      delegationMode={delegationMode}
                      setDelegationMode={setDelegationMode}
                      setView={setView}
                      subagentConcurrency={subagentConcurrency}
                      setSubagentConcurrency={setSubagentConcurrency}
                      subagentTotal={subagentTotal}
                      setSubagentTotal={setSubagentTotal}
                      setSwarmModeEnabled={setSwarmModeEnabled}
                      setSwarmMode={setSwarmMode}
                      setSwarmConcurrency={setSwarmConcurrency}
                      models={models}
                      selectedModel={selectedModel}
                      setSelectedModel={setSelectedModel}
                      setReasoningEffort={setReasoningEffort}
                      reasoningEffort={reasoningEffort}
                      persistComposerPreference={persistComposerPreference}
                      effortLadder={effortLadder}
                      effortLabels={effortLabels}
                      handlePolish={handlePolish}
                      polishing={polishing}
                      handleAttach={handleAttach}
                      uploading={uploading}
                      flash={flash}
                      handleVoiceTranscript={handleVoiceTranscript}
                      voiceConversationEnabled={voiceConversationEnabled}
                      view={view}
                      activeThreadId={activeThreadId}
                      voiceTurnActive={voiceTurnActive}
                      voiceResumeToken={voiceResumeToken}
                      voiceConversationEnabledRef={voiceConversationEnabledRef}
                      setVoiceConversationEnabled={setVoiceConversationEnabled}
                      freeNote={freeNote}
                      freeProviders={freeProviders}
                      freeReadError={freeReadError}
                      refreshFreeCatalog={refreshFreeCatalog}
                      freeRefreshing={freeRefreshing}
                      setSettingsInitialTab={setSettingsInitialTab}
                      setModels={setModels}
                      slashCommands={slashCommands}
                      slashCommandsError={slashCommandsError}
                      mentionAgents={mentionAgents}
                      mentionAgentsState={mentionAgentsState}
                      botsError={botsError}
                      switchAgentFromTag={switchAgentFromTag}
                      queuedSends={queuedSends.pending}
                      onCancelQueuedSend={(id) =>
                        setQueuedSends((current) => cancelQueuedSend(current, id))
                      }
                    />
                  </div>
                ) : null}

                {/* One inspector, chat-only.

            It shares a flex row with the chat column, so it has to be gated
            explicitly: ungated it became the row's only child in every other
            view and rendered as a 320px block against the left edge,
            underneath a section it had nothing to do with - measured on
            Overview, where the atlas was clipped at the same 540px line so the
            drawer could start there. A section that opens a conversation does
            so by switching to chat (`onOpenThread`), which is where the
            inspector still lives.

            The old pair of asides (agent workspace at xl, project inspector at
            lg) is now the one inspector's Agent and Conversation tabs, so the
            session's product and the project metadata share one column instead
            of competing for the row. `inspectorOpen` and `workspaceOpen` stay
            mutually exclusive - each opener clears the other - so exactly one
            of the gates below renders it. */}
                {view === "chat" && inspectorOpen && (chatInspector)}
                {view === "chat" && !inspectorOpen && inspectorVisible && (chatInspector)}
              </div>
              )}
            />
          </ErrorBoundary>
        </main>
      </div>

      {LION_PET_ENABLED && <LionPet
        state={lionState}
        {...(lionMessage ? { message: lionMessage } : {})}
        onOpenChat={() => setView("chat")}
      />}

      <BotDetailPanel
        bot={inspectedBot}
        onClose={() => setInspectedBot(null)}
        onChat={handleChatWithBot}
        onProjectCreated={async (projectId) => {
          // Open the project that was just created instead of dropping the
          // operator on an unselected list where they must hunt for it.
          setView("projects", { project: projectId });
          try {
            setProjects(await listProjects());
          } catch (error) {
            flash(
              `Project ${projectId} was created, but the project list could not refresh. ${errMsg(error)}`,
            );
            return;
          }
          flash(
            `Project created with ${inspectedBot?.display_name || inspectedBot?.name || "the bot"} as lead (${projectId}).`,
          );
        }}
      />
    </div>
  );
}
