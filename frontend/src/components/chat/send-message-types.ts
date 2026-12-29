/**
 * The send path's contract: what the shell hands the hook, what the hook hands
 * back, and the shape of the replay/failure values that cross the boundary.
 *
 * Responsibility: types only. The behavior lives in `use-send-message.ts` and
 * its helpers, so this module carries no runtime code and no state.
 */
import type { Dispatch, SetStateAction } from "react";
import type { BotProfile } from "@/types/bots";
import type { ChatMessage, Thread, ToolCall } from "@/types/chat";
import type { StreamReconnectStatus } from "@/lib/chat-stream";
import type { FrameBatcher } from "@/lib/frame-batch";
import type { ThreadMeta } from "@/lib/history-store";
import type { EffortChoice } from "@/lib/reasoning-effort";
import type { PreparedReplay } from "@/lib/runs";
import type { SubagentTask, TodoPlan } from "@/lib/sse-reducer";
import type { TokenUsage } from "@/lib/threads-ext";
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

/** The server-prepared replay a regenerate or edit turn runs instead of a new one. */
export interface SendReplayOptions {
  prepared: PreparedReplay;
  supersedeIds: string[];
  appendUserMessage: boolean;
}

/** Per-call options: a voice turn, or a replay of an existing one. */
export interface SendMessageCallOptions {
  voiceTurn?: boolean;
  replay?: SendReplayOptions;
}

export type DraftProjectScope = (projectId: string | null) => {
  projectId: string | null;
  workspace: string | null;
};

export type PersistLocalHistory = (
  operation: () => Promise<void>,
  failureMessage: string,
) => Promise<boolean>;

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
  draftProjectScope: DraftProjectScope;
  /** The committed local thread metadata cache, keyed by thread id. */
  localThreadMetaRef: { current: Record<string, ThreadMeta> };
  /** Archive a local write and report its failure; true when it landed. */
  persistLocalHistory: PersistLocalHistory;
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
    options?: SendMessageCallOptions,
  ) => Promise<boolean>;
}
