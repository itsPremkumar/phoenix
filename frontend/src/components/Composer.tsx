"use client";

import {
  AlertTriangle,
  AtSign,
  Check,
  ChevronRight,
  Clock,
  Layers,
  Loader2,
  Send,
  SlidersHorizontal,
  Square,
  Terminal,
  Wand2,
  X,
} from "lucide-react";
import type React from "react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { ApexModePicker } from "@/components/ApexModePicker";
import { ComposerModelChip } from "@/components/chat/composer/ComposerModelChip";
import { ComposerModes } from "@/components/chat/composer/ComposerModes";
import { ComposerVoice } from "@/components/chat/composer/ComposerVoice";
import type { QueuedSend } from "@/components/chat/composer/queued-send";
import { hasSlashArguments } from "@/components/chat/composer/slash-submit";
import { useMentionPalette } from "@/components/chat/use-mention-palette";
import { DelegationPlanPreview } from "@/components/DelegationPlanPreview";
import { InsertMenu } from "@/components/InsertMenu";
import { ReasoningEffortPicker } from "@/components/ReasoningEffortPicker";
import {
  applyMention,
  buildMentionRows,
  countMentionTokens,
  departmentRoleIndex,
  findMentionAtCaret,
  type MentionAgent,
  type MentionRow,
  parseMentions,
  rosterHandles,
} from "@/lib/agent-mentions";
import {
  type CommandCatalogEntry,
  configureProviderCredentials,
  fetchCommandCatalog,
} from "@/lib/api";
import { getArenaConfig } from "@/lib/arena";
import { branding } from "@/lib/branding";
import { availableChatModes, chatModesByGroup, type ExecutionModeSettings } from "@/lib/chat-modes";
import type { SlashCommand } from "@/lib/commands";
import {
  buildDelegationGroups,
  buildEngineGroups,
  engineTargetView,
  engineValue,
  optionText,
  selectedDetail,
} from "@/lib/delegation-mode-view";
import {
  DEFAULT_DELEGATION_MODE,
  DELEGATION_PREFERENCE_WRITE_FAILED_EVENT,
  type DelegationWriteFailure,
  defaultStorage,
  hydrateDelegationMode,
  reconcileDelegationMode,
  storeDelegationMode,
} from "@/lib/delegation-preference";
import type { FreeProviderHealth } from "@/lib/freeModels";
import { type MentionPreviewResponse, previewMentions } from "@/lib/groups-profile";
import { errMsg } from "@/lib/http";
import { QUICK_KEY_PROVIDERS } from "@/lib/model-menu";
import {
  DEFAULT_EFFORT,
  type EffortChoice,
  FALLBACK_LABELS,
  FALLBACK_LADDER,
} from "@/lib/reasoning-effort";
import {
  buildCommandHierarchy,
  describePalette,
  filterCommandsWithFamilies,
  type PaletteCommand,
  runnableHeadline,
  splitRunnableRows,
} from "@/lib/slash-command-palette";
import { concurrencyForTotal, concurrencyOptionsForTotal } from "@/lib/subagent-capacity";
import { listSubagentCatalog, type SubagentDef } from "@/lib/subagents";
import {
  SWARM_PREFERENCE_WRITE_FAILED_EVENT,
  type SwarmWriteFailure,
} from "@/lib/swarm-preference";
import { useNoticeTimer } from "@/lib/use-notice";
import type { AIModel, SlashCommandInfo } from "@/types/chat";

const DEFAULT_CORE_COMMANDS: SlashCommandInfo[] = [
  {
    command: "/goal",
    category: "mission",
    description: "Record and manage durable goal loops",
    usage: "/goal create <objective> | status | pause | resume | cancel | list",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/loop",
    category: "mission",
    description: "Start and manage dispatched goal loops",
    usage: "/loop start <objective> | status | pause | resume",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/plan",
    category: "planning",
    description: "Compile 8-dimensional strategic meta-plan",
    usage: "/plan <prompt>",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/swarm",
    category: "swarm",
    description: "Orchestrate multi-agent specialized swarms",
    usage: "/swarm create <name>",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/agent",
    category: "agent",
    description: "Spawn, inspect, or manage autonomous agents",
    usage: "/agent spawn <role> | list",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/research",
    category: "research",
    description: "Deep multi-stage web and codebase research",
    usage: "/research <query>",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/code",
    category: "coding",
    description: "Inspect, write, and refactor code modules",
    usage: "/code <task>",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/memory",
    category: "memory",
    description: "Store, search, and withdraw durable memories",
    usage: "/memory remember <fact> | search <query> | forget <id>",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/context",
    category: "context",
    description: "Inspect context tokens, budget, and prune",
    usage: "/context",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/skills",
    category: "skills",
    description: "Manage agent procedural skills and extensions",
    usage: "/skills list | create | test",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/model",
    category: "model",
    description: "Show the configured models and the active one",
    usage: "/model",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/tools",
    category: "tools",
    description: "List the tools available in this session",
    usage: "/tools",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/mcp",
    category: "tools",
    description: "Model Context Protocol servers and resources",
    usage: "/mcp",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/verify",
    category: "verification",
    description: "Run automated tests, linters, and invariants",
    usage: "/verify all",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/browser",
    category: "browser",
    description: "Launch and inspect headless browser sessions",
    usage: "/browser open <url>",
    is_core: true,
    is_autonomous_trigger: true,
    requires_approval: false,
  },
  {
    command: "/learn",
    category: "rsi",
    description: "Extract and store operational learnings",
    usage: "/learn save",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/session",
    category: "session",
    description: "List conversations and start new ones",
    usage: "/session list | new [title]",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
  {
    command: "/schedule",
    category: "schedule",
    description: "Create and manage durable scheduled jobs",
    usage: "/schedule <cron | every 30m> <prompt> | list | pause | resume | remove | runs",
    is_core: true,
    is_autonomous_trigger: false,
    requires_approval: false,
  },
];

/**
 * Why a registry row cannot run even though it is listed, or null.
 *
 * `executable` is the server's own verdict (catalog switch on, a handler
 * bound, and no review gate). A handler-less row already carries its own
 * badge, so this speaks only for rows that badge does not explain: a handled
 * row blocked by a review gate, or every row while the catalog is disabled.
 */
function nonExecutableLabel(
  entry: { executable?: boolean | null; has_handler?: boolean | null } | undefined,
  catalogEnabled: boolean | null,
): string | null {
  if (entry?.executable !== false || entry.has_handler === false) return null;
  if (catalogEnabled === false) return "catalog disabled";
  if (entry.has_handler === true) return "approval required";
  return "not executable";
}

/** Per-row badge for a listed command the registry says cannot execute. */
function NonExecutableBadge({
  entry,
  catalogEnabled,
}: {
  entry: { executable?: boolean | null; has_handler?: boolean | null } | undefined;
  catalogEnabled: boolean | null;
}) {
  const label = nonExecutableLabel(entry, catalogEnabled);
  if (label === null) return null;
  return (
    <span
      className="text-[11px] uppercase tracking-wider px-1.5 py-0.5 rounded bg-warning/10 text-warning font-semibold shrink-0"
      title={
        label === "catalog disabled"
          ? "The Gateway's command catalog is disabled, so no command can execute right now"
          : "The registry reports this command cannot execute without human approval"
      }
    >
      {label}
    </span>
  );
}

interface ComposerProps {
  input: string;
  setInput: React.Dispatch<React.SetStateAction<string>>;
  onSubmit: () => void;
  /** Persistent project or standalone scope control owned by the chat shell. */
  projectPicker?: React.ReactNode;
  onStop?: () => void;
  isLoading: boolean;
  models: AIModel[];
  selectedModel: string;
  onSelectModel: (modelId: string) => void;
  /** Polish the draft with AI before sending. */
  onPolish?: () => void;
  polishing?: boolean;
  /** Attach files to the active conversation. */
  onAttach?: (files: FileList) => void;
  uploading?: boolean;
  /** Pasted/dropped images land here so the host can upload them. */
  onPasteFiles?: (files: File[]) => void;
  /** Mic dictation: host transcribes and inserts text at the cursor. */
  onDictate?: (text: string) => void;
  dictating?: boolean;
  /** Final hands-free transcript callback lifted to the chat host. */
  onVoiceTranscript?: (text: string) => void;
  /** Parent-owned conversation controls keep voice bound to this thread/view. */
  voiceConversationEnabled?: boolean;
  voiceConversationScopeKey?: string;
  voiceConversationTurnActive?: boolean;
  voiceResumeToken?: number;
  onVoiceConversationStateChange?: (active: boolean) => void;
  /** Honest free-model status line shown under the selector tooltip. */
  freeNote?: string | null;
  /** Per-provider probe results, so the menu can show health beside each model. */
  freeProviders?: FreeProviderHealth[];
  /** Why the last catalog read failed; `null` means it succeeded. */
  freeReadError?: string | null;
  /** Live probe and refresh of free models */
  onRefreshFree?: () => Promise<void> | void;
  refreshingFree?: boolean;
  /** Redirect to the full Model & API Key Configuration Page in Settings */
  onOpenModelSettings?: () => void;
  /** Callback when models/keys are updated inline */
  onModelsUpdated?: () => Promise<void> | void;
  /** All shortcut commands (for the "/" palette). */
  slashCommands?: SlashCommand[];
  /** When the parent's shortcut registry read failed, say so instead of showing zero rows. */
  slashCommandsError?: string | null;
  /**
   * Roster rows the `@` tag palette offers (`GET /api/bots`).
   *
   * Deliberately distinct from `slashCommands`: a command is a verb the server
   * executes, a tag is a recipient the server's mention grammar resolves. They
   * come from different surfaces and are never merged into one list.
   */
  mentionAgents?: MentionAgent[];
  /**
   * Whether the roster behind `mentionAgents` is readable.
   *
   * `unavailable` is a real state and renders as such. A failed roster read must
   * never answer "no agents available", which claims the fleet is empty — a
   * claim about the workspace that nothing measured.
   */
  mentionAgentsState?: "loading" | "ready" | "unavailable";
  /** The server's own reason when `mentionAgentsState` is `unavailable`. */
  mentionAgentsError?: string | null;
  /** Handle of the agent currently driving this chat, so it is not offered again. */
  activeAgentHandle?: string | null;
  /**
   * Make `handle` the agent this conversation runs on.
   *
   * Omit this and the "bot mode" rows disappear entirely. A switch control with
   * no handler could only ever be a no-op, and a control that can never succeed
   * is not a control.
   */
  onMentionSwitchAgent?: (handle: string) => void;
  /**
   * Selected reasoning effort. Omit `onEffortChange` to hide the picker
   * entirely — a read-only surface should not show a control it cannot drive.
   */
  effort?: EffortChoice;
  onEffortChange?: (effort: EffortChoice) => void;
  /** Selected native task mode: off, automatic, a category, or a catalog worker. */
  delegationMode?: string;
  onDelegationModeChange?: (mode: string) => void;
  swarmModeEnabled?: boolean;
  onSwarmModeEnabledChange?: (enabled: boolean) => void;
  swarmMode?: string;
  onSwarmModeChange?: (mode: string) => void;
  swarmConcurrency?: number;
  onSwarmConcurrencyChange?: (n: number) => void;
  /**
   * The backend's execution settings, when the host has read them.
   *
   * Omitted means "not reported", so every catalog mode stays offered. A
   * choice the backend sends as `null` hides its modes in the sheet instead of
   * rendering a control the backend says does not exist.
   */
  modeSettings?: ExecutionModeSettings | null;
  /**
   * Open the workspace view that owns another execution engine.
   *
   * Arena, dynamic workflow, council and staged deliberation each run their own
   * engine with its own lifecycle, so the picker cannot select them for this
   * message — it navigates to where they are chosen. Omit and the engine rows
   * are omitted too, rather than offering a control that goes nowhere.
   */
  onDelegationEngineChange?: (view: string) => void;
  subagentConcurrency?: number;
  onSubagentConcurrencyChange?: (count: number) => void;
  subagentTotal?: number;
  onSubagentTotalChange?: (count: number) => void;
  /** Canonical ladder + labels from `GET /api/models` (weakest → strongest). */
  effortLadder?: readonly string[];
  effortLabels?: Readonly<Record<string, string>>;
  /** Name of the current active bot for the placeholder */
  botDisplayName?: string;
  /**
   * The group room name (for a group chat). When provided, the composer calls
   * `GET /groups/{name}/mentions/preview` on each draft change so the server's
   * exact resolution is shown live — including `@role:` resolution and the
   * fan-out ceiling that the client cannot know. Omit for a DM thread.
   */
  roomName?: string | null;
  /**
   * The thread ID (for a DM). When provided with `roomName` absent, the
   * server preview is skipped and the client mirror is used — DMs have no
   * server-side role index, so `@role:` would be an unresolvable claim.
   */
  threadId?: string | null;
  /** Current user's handle (to exclude from @everyone fan-out). */
  currentUserHandle?: string | null;
  /**
   * Messages kept from a busy run, in dispatch order.
   *
   * Enter during a run moves the draft here instead of doing nothing; each
   * chip is one message that will be sent when its run settles.
   */
  queuedSends?: QueuedSend[];
  /** Drop one queued message before it is sent. */
  onCancelQueuedSend?: (id: string) => void;
}

export function Composer({
  input,
  setInput,
  onSubmit,
  projectPicker,
  onStop,
  isLoading,
  botDisplayName,
  models,
  selectedModel,
  onSelectModel,
  onPolish,
  polishing,
  onAttach,
  uploading,
  onPasteFiles,
  onDictate,
  dictating,
  onVoiceTranscript,
  voiceConversationEnabled,
  voiceConversationScopeKey,
  voiceConversationTurnActive,
  voiceResumeToken,
  onVoiceConversationStateChange,
  freeNote,
  freeProviders,
  freeReadError,
  onRefreshFree,
  refreshingFree,
  onOpenModelSettings,
  onModelsUpdated,
  slashCommands,
  slashCommandsError = null,
  mentionAgents = [],
  mentionAgentsState = "ready",
  mentionAgentsError = null,
  activeAgentHandle = null,
  onMentionSwitchAgent,
  effort = DEFAULT_EFFORT,
  onEffortChange,
  delegationMode = DEFAULT_DELEGATION_MODE,
  onDelegationModeChange,
  onDelegationEngineChange,
  subagentConcurrency = 3,
  onSubagentConcurrencyChange,
  subagentTotal = 6,
  onSubagentTotalChange,
  swarmModeEnabled = false,
  onSwarmModeEnabledChange,
  swarmMode = "auto",
  onSwarmModeChange,
  swarmConcurrency = 4,
  onSwarmConcurrencyChange,
  modeSettings,
  effortLadder = FALLBACK_LADDER,
  effortLabels = FALLBACK_LABELS,
  roomName = null,
  currentUserHandle = null,
  queuedSends = [],
  onCancelQueuedSend,
}: ComposerProps) {
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  /** Whether the message box has focus, for the inline shortcut strip. */
  const [inputFocused, setInputFocused] = useState(false);
  /** Whether files are being dragged over the composer card. */
  const [dragActive, setDragActive] = useState(false);
  const [subagentChoices, setSubagentChoices] = useState<SubagentDef[] | null>(null);
  const [subagentCatalogError, setSubagentCatalogError] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    void listSubagentCatalog()
      .then((rows) => {
        if (active) {
          setSubagentChoices(rows.filter((row) => row.enabled === true && !row.conflict));
          setSubagentCatalogError(null);
        }
      })
      .catch((error: unknown) => {
        if (active) setSubagentCatalogError(error instanceof Error ? error.message : String(error));
      });
    return () => {
      active = false;
    };
  }, []);
  /**
   * The subagent picker, grouped by what the choice actually is.
   *
   * Memoised on the catalog itself rather than recomputed per render, so the
   * grouping cannot reshuffle between keystrokes while a run streams.
   */
  const delegationGroups = useMemo(
    () => buildDelegationGroups({ choices: subagentChoices, error: subagentCatalogError }),
    [subagentChoices, subagentCatalogError],
  );
  /**
   * The label the complete selector shows for the selected row.
   *
   * `ComposerModes` can only label what `CHAT_MODES` declares; the runtime
   * `type:*` workers exist only in this catalog read, so the selected row's
   * own label is handed to the chip instead of letting it read `Mode: type:foo`.
   */
  const selectedDelegationLabel = useMemo(() => {
    for (const group of delegationGroups) {
      const found = group.options.find((option) => option.value === delegationMode);
      if (found) return found.label;
    }
    return "";
  }, [delegationGroups, delegationMode]);

  /**
   * Delegation-mode persistence, owned here rather than in `ChatView`.
   *
   * `Composer` is the only place that holds the **catalog**, and a stored mode
   * is only safe to restore if the catalog still offers it - a renamed or
   * removed custom agent would otherwise leave the selector parked on a mode
   * that resolves to nothing. `ChatView` holds the value as plain state, so the
   * restore pushes up through `onDelegationModeChange` and the correction
   * follows the same path.
   *
   * `readyRef` is load-bearing: without it the write effect would fire on first
   * paint and write the default `off` over the stored value *before* the restore
   * had read it, so the preference would be destroyed by the act of restoring it.
   */
  const delegationModeReady = useRef(false);
  // The mount-only restore below must call the LATEST callback without
  // re-running when its identity changes: a dep on the prop would re-read the
  // stored mode on every parent render. A ref is the honest dependency here -
  // refs are stable - so the effect needs no lint suppression.
  const onDelegationModeChangeRef = useRef(onDelegationModeChange);
  useEffect(() => {
    onDelegationModeChangeRef.current = onDelegationModeChange;
  }, [onDelegationModeChange]);
  /** The mode as of the latest render, so the restore can tell "still default". */
  const delegationModeRef = useRef(delegationMode);
  useEffect(() => {
    delegationModeRef.current = delegationMode;
  }, [delegationMode]);
  /** The value just restored, so it is not written straight back to the server. */
  const restoredDelegationModeRef = useRef<string | null>(null);
  /**
   * Restore the mode from the server preference **after** the read resolves.
   *
   * The storage adapter is server-backed, so reading it synchronously on the
   * first paint answered `null` (the request had not landed) and the write
   * effect below stored the default over the saved value before the answer
   * arrived - the preference was destroyed by the act of restoring it. Awaiting
   * hydration first, and only then marking the mode ready, keeps both effects
   * away from the stored value until it is actually known.
   */
  useEffect(() => {
    let active = true;
    void hydrateDelegationMode().then((stored) => {
      if (!active) return;
      const current = delegationModeRef.current;
      // An operator who chose a mode while the read was in flight outranks the
      // stored one; only the untouched default may be replaced.
      if (stored && stored !== current && current === DEFAULT_DELEGATION_MODE) {
        restoredDelegationModeRef.current = stored;
        onDelegationModeChangeRef.current?.(stored);
      } else if (current !== DEFAULT_DELEGATION_MODE && current !== stored) {
        // That in-flight choice was not written either - the write effect is
        // gated on `ready` - so persist it now instead of losing it.
        storeDelegationMode(defaultStorage(), current);
      }
      delegationModeReady.current = true;
    });
    return () => {
      active = false;
    };
    // Mount only: this is a restore, not a subscription to the value.
  }, []);

  /**
   * The mode families the running backend still exposes.
   *
   * The static catalog declares what this build can offer; `modeSettings` is
   * what the server says it actually exposes. A stored mode must satisfy both
   * to be restored, and an unreported choice (`undefined`) hides nothing.
   */
  const backendModeValues = useMemo(
    () => new Set(availableChatModes(modeSettings).map((mode) => mode.value)),
    [modeSettings],
  );

  /** Drop a stored mode the current catalog no longer offers. */
  useEffect(() => {
    if (!delegationModeReady.current) return;
    const catalogValues = delegationGroups
      .flatMap((group) => group.options.map((option) => option.value))
      .filter(Boolean);
    // An empty catalog cannot verify anything, and treating "not loaded" as
    // "invalid" would make the restored setting depend on load ordering.
    if (!catalogValues.length) return;
    const available = catalogValues.filter((value) =>
      // `type:` workers ride the delegation engine and have no catalog row of
      // their own; every other value is a row the server must still expose.
      value.startsWith("type:") ? backendModeValues.has("auto") : backendModeValues.has(value),
    );
    // `off` is the fallback, never a dead value: reconciling to it must remain
    // possible even on a server that hides the answer group.
    if (!available.includes(DEFAULT_DELEGATION_MODE)) {
      available.push(DEFAULT_DELEGATION_MODE);
    }
    const { mode, restored } = reconcileDelegationMode(delegationMode, available);
    if (!restored) onDelegationModeChange?.(mode);
  }, [delegationGroups, delegationMode, onDelegationModeChange, backendModeValues]);

  useEffect(() => {
    if (!delegationModeReady.current) return;
    // The restore already came from the server; writing it back would be a
    // second write for one value.
    if (restoredDelegationModeRef.current === delegationMode) {
      restoredDelegationModeRef.current = null;
      return;
    }
    storeDelegationMode(defaultStorage(), delegationMode);
  }, [delegationMode]);

  /**
   * Roll the optimistic preference back when its server write is refused.
   *
   * The adapters already roll the store's cached value back; the React state
   * above them is a second copy. Without this listener a rejected write left
   * the selector showing a mode the server never stored, and the choice
   * vanished on the next reload with no explanation. The event carries the
   * previous value and the reason, so the visible state agrees with the store
   * again and the failure is named instead of silent.
   */
  const [preferenceWriteError, setPreferenceWriteError] = useState<string | null>(null);
  const { flash: flashPreferenceWriteError } = useNoticeTimer(setPreferenceWriteError, 8000);
  useEffect(() => {
    if (typeof window === "undefined") return;
    const onDelegationWriteFailed = (event: Event) => {
      const detail = (event as CustomEvent<DelegationWriteFailure>).detail;
      const previous = detail.previous ?? DEFAULT_DELEGATION_MODE;
      // The store is already back on `previous`; skip the write effect that
      // the rollback state change would otherwise trigger.
      restoredDelegationModeRef.current = previous;
      onDelegationModeChange?.(previous);
      flashPreferenceWriteError(
        `The delegation mode was not saved: ${detail.reason}. The previous mode was restored.`,
      );
    };
    const onSwarmWriteFailed = (event: Event) => {
      const detail = (event as CustomEvent<SwarmWriteFailure>).detail;
      const previous = detail.previous ?? { enabled: false, mode: "auto", concurrency: 4 };
      onSwarmModeEnabledChange?.(previous.enabled);
      onSwarmModeChange?.(previous.mode);
      onSwarmConcurrencyChange?.(previous.concurrency);
      flashPreferenceWriteError(
        `The swarm preference was not saved: ${detail.reason}. The previous setting was restored.`,
      );
    };
    window.addEventListener(DELEGATION_PREFERENCE_WRITE_FAILED_EVENT, onDelegationWriteFailed);
    window.addEventListener(SWARM_PREFERENCE_WRITE_FAILED_EVENT, onSwarmWriteFailed);
    return () => {
      window.removeEventListener(DELEGATION_PREFERENCE_WRITE_FAILED_EVENT, onDelegationWriteFailed);
      window.removeEventListener(SWARM_PREFERENCE_WRITE_FAILED_EVENT, onSwarmWriteFailed);
    };
  }, [
    onDelegationModeChange,
    onSwarmModeEnabledChange,
    onSwarmModeChange,
    onSwarmConcurrencyChange,
    flashPreferenceWriteError,
  ]);
  /**
   * Whether Arena reports itself enabled, read from the Gateway.
   *
   * A real measurement, not a guess: the Arena row is only offered as usable
   * when `GET /arena/config` said so. A failed or absent read leaves the row
   * alone rather than hiding a working feature — the Arena panel itself is the
   * authority, and this control only refuses to claim more than it measured.
   */
  const [arenaEnabled, setArenaEnabled] = useState<boolean | null>(null);
  useEffect(() => {
    let active = true;
    void getArenaConfig()
      .then((cfg) => {
        if (active) setArenaEnabled(cfg.enabled);
      })
      .catch(() => {
        if (active) setArenaEnabled(null);
      });
    return () => {
      active = false;
    };
  }, []);
  const engineGroups = useMemo(() => buildEngineGroups({ arenaEnabled }), [arenaEnabled]);
  /**
   * Open the surface that owns an engine row.
   *
   * The picker's `value` is a real delegation mode, so selecting an engine row
   * navigates and the control renders the unchanged delegation mode again. That
   * is intentional: an engine is not a delegation mode, and letting it linger as
   * the selected value would imply the next message runs as an Arena.
   */
  const openEngine = (next: string) => {
    const view = engineTargetView(engineGroups, next);
    if (view) onDelegationEngineChange?.(view);
  };
  /**
   * The tooltip for the closed control.
   *
   * Popup rows are deliberately short so the OS-drawn list stays a scannable
   * width; the unabridged description of the *selected* choice is shown here
   * instead, so shortening the row costs the operator no information. A failed
   * catalog read outranks it, because the reason is the only thing that matters
   * then.
   */
  const delegationTitle = subagentCatalogError
    ? `Subagent catalog unavailable: ${subagentCatalogError}`
    : selectedDetail(delegationGroups, delegationMode) ||
      "Choose whether and how Phoenix delegates this message";
  /**
   * The scroll container holding the palette rows.
   *
   * The list is no longer eight rows, so keyboard navigation can move the
   * highlight past the visible window; without scrolling it into view the
   * selected row exists somewhere off-screen and the palette looks stuck.
   */
  const paletteListRef = useRef<HTMLDivElement>(null);
  /**
   * The command token just completed by picking a row.
   *
   * `selectCommand` writes `/<command> ` back into the draft, and the reset
   * effect below fires on every input change — so without this the palette
   * would reopen the instant a row was chosen, showing the very row that was
   * just picked. Recording what was completed lets the effect tell "the
   * operator typed more" (reopen) from "we filled it in" (stay closed).
   */
  const [completedToken, setCompletedToken] = useState<string | null>(null);
  const [availableCommands, setAvailableCommands] = useState<CommandCatalogEntry[]>(() =>
    DEFAULT_CORE_COMMANDS.map((command) => ({ ...command, executable: null })),
  );
  const [registryError, setRegistryError] = useState<string | null>(null);
  /**
   * The server's command-catalog switch.
   *
   * `null` = not reported (the read failed, or an older Gateway). `false`
   * means nothing can execute even when a row has a handler, which the
   * palette must say rather than presenting the rows as usable.
   */
  const [commandCatalogEnabled, setCommandCatalogEnabled] = useState<boolean | null>(null);
  // Either registry read failing is an explicit state; an empty palette is not
  // the same as an unavailable registry.
  const registryUnavailable = registryError ?? slashCommandsError ?? null;
  const [selectedIndex, setSelectedIndex] = useState<number>(0);
  const [isDismissed, setIsDismissed] = useState<boolean>(false);
  /**
   * The `@` picker's own selection and dismissal.
   *
   * Separate from the `/` palette's `selectedIndex` because one shared index
   * would highlight the wrong row in whichever palette happened to be open. The
   * two can never be open together — `/` only matches while the value starts
   * with it and holds no space, so `/goal ship @bo` has already closed it.
   */
  const [mentionIndex, setMentionIndex] = useState<number>(0);
  const [mentionDismissed, setMentionDismissed] = useState<boolean>(false);
  /**
   * Caret offset, tracked explicitly.
   *
   * `@` opens mid-sentence, so the palette cannot be derived from the whole
   * value the way `/` is — it must know where the caret actually is. A
   * controlled `<textarea>` keeps its caret in the DOM, which a render cannot
   * read, so every event that can move it reports it here.
   */
  const [caret, setCaret] = useState<number>(0);

  /**
   * The id base for the two keyboard-driven palettes.
   *
   * Focus stays in the textarea while the palettes are navigated, so the
   * highlighted row can only be announced through `aria-activedescendant` -
   * which needs stable option ids that stay unique when two composers share a
   * page.
   */
  const paletteIdBase = useId();
  const mentionListboxId = `${paletteIdBase}-mention`;
  const slashListboxId = `${paletteIdBase}-slash`;

  /**
   * Slash command family expansion state.
   * Tracks which command families are expanded to show subcommands.
   */
  const [expandedFamilies] = useState<Set<string>>(new Set());
  const [navigationPath] = useState<string[]>([]);

  // Load registered backend commands on mount, then merge the prop list.
  // A failed registry read keeps the local defaults (so the palette still works)
  // but is disclosed: a backend whose command registry could not be read must
  // not look identical to one that simply has no custom commands.
  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const catalog = await fetchCommandCatalog();
        if (cancelled) return;
        // The switch is a fact even when the registry lists no rows, so it is
        // recorded before the row-count guard below.
        setCommandCatalogEnabled(catalog.enabled);
        if (catalog.commands.length > 0) {
          setAvailableCommands(catalog.commands);
          setRegistryError(null);
        }
      } catch (err) {
        if (cancelled) return;
        setRegistryError(`Backend command registry unavailable — ${errMsg(err)}`);
      }
    }
    void load();
    return () => {
      cancelled = true;
    };
  }, []);

  // Unified command source: backend registry wins, prop shortcuts fill gaps.
  //
  // The prop rows carry the registry's own `command` spelling (leading slash
  // included) under `name`, so the prefix is stripped before comparing and
  // re-added exactly once. Without this every prop row missed the `seen` set
  // and the palette listed the whole registry twice, the copy as `//about`.
  const mergedCommands = useMemo(() => {
    const seen = new Set(availableCommands.map((c) => c.command.toLowerCase()));
    const extra: CommandCatalogEntry[] = [];
    for (const c of slashCommands || []) {
      const bare = c.name.replace(/^\/+/, "");
      if (!bare || seen.has(`/${bare}`.toLowerCase())) continue;
      seen.add(`/${bare}`.toLowerCase());
      extra.push({
        command: `/${bare}`,
        category: c.category || "general",
        description: c.description || "Run this shortcut",
        usage: c.usage || `/${bare}`,
        is_core: false,
        is_autonomous_trigger: false,
        requires_approval: false,
        executable: null,
      });
    }
    return [...availableCommands, ...extra];
  }, [availableCommands, slashCommands]);

  // Build command hierarchy with family metadata for subcommand expansion
  const commandHierarchy = useMemo(
    () =>
      buildCommandHierarchy(
        mergedCommands.map((c) => ({
          command: c.command,
          category: c.category,
          description: c.description,
          usage: c.usage,
          // The registry's own verdict, tri-state. `is_core` is a catalog
          // grouping fact, not a measurement that a handler is bound.
          hasHandler: c.has_handler ?? null,
        })),
      ),
    [mergedCommands],
  );

  // Filter commands with family-aware logic (supports subcommand expansion)
  const palette = useMemo(() => {
    const prefix = input.trim();
    if (!prefix.startsWith("/")) {
      return { rows: [], applicable: false, prefix, matched: 0, total: commandHierarchy.length };
    }
    const filtered = filterCommandsWithFamilies(
      commandHierarchy,
      input.trim(),
      expandedFamilies,
      navigationPath,
    );
    return {
      rows: filtered,
      applicable: true,
      prefix: input.trim(),
      matched: filtered.length,
      total: commandHierarchy.length,
    };
  }, [commandHierarchy, input, expandedFamilies, navigationPath]);
  const suggestions = useMemo(() => (isDismissed ? [] : palette.rows), [isDismissed, palette.rows]);

  /**
   * "Runnable only" — hide rows the registry positively reports as handler-less.
   *
   * Off by default: the palette is the complete catalog, and filtering it on
   * load would re-hide the 407 rows this surface exists to disclose. When on,
   * only `hasHandler === false` rows are hidden — `null` (the read did not say)
   * stays visible, because unknown is not negative. The footer names how many
   * rows the toggle hid, so a short list never reads as the whole catalog.
   */
  const [runnableOnly, setRunnableOnly] = useState(false);
  const { visible: visibleSuggestions, hidden: hiddenByToggle } = useMemo(
    () => (runnableOnly ? splitRunnableRows(suggestions) : { visible: suggestions, hidden: 0 }),
    [runnableOnly, suggestions],
  );

  /** Registry-level truth for the headline: runnable of listed. */
  const listedCount = mergedCommands.length;
  const runnableCount = useMemo(
    () =>
      runnableHeadline(mergedCommands.map((c) => ({ hasHandler: c.has_handler ?? null }))).runnable,
    [mergedCommands],
  );

  /**
   * The registry row behind each palette entry, by command.
   *
   * The family hierarchy carries only what it groups by; the executable badge
   * needs the server's verdict, which travels on the merged rows.
   */
  const registryRowByCommand = useMemo(
    () =>
      new Map(mergedCommands.map((command) => [command.command.toLowerCase(), command] as const)),
    [mergedCommands],
  );

  // A new filter changes which row index 0 points at; without a reset, Enter
  // would commit the row that *used* to be highlighted — a different command
  // than the one on screen. Adjusted during render (React's "state from props"
  // pattern) so the stale index never reaches a commit.
  const [prevRunnableOnly, setPrevRunnableOnly] = useState(runnableOnly);
  if (prevRunnableOnly !== runnableOnly) {
    setPrevRunnableOnly(runnableOnly);
    setSelectedIndex(0);
  }

  // ── `@` tag palette ────────────────────────────────────────────────────────
  //
  // Three separate derivations, because they answer three different questions
  // and each has its own honest failure state:
  //
  //   rosterRows — what CAN be tagged        (a failed read answers nothing)
  //   trigger    — is the caret inside `@…`  (pure caret geometry)
  //   filtered   — what should be offered    (bounded, and says what it hid)

  /** Every tag this roster supports, in pick order. */
  const rosterRows = useMemo(
    () =>
      buildMentionRows({
        agents: mentionAgents,
        activeHandle: activeAgentHandle,
        allowSwitch: typeof onMentionSwitchAgent === "function",
      }),
    [mentionAgents, activeAgentHandle, onMentionSwitchAgent],
  );

  const {
    trigger: mentionTrigger,
    filter: mentionFilter,
    rows: mentionRows,
    sections,
  } = useMentionPalette({
    text: input,
    caret,
    dismissed: mentionDismissed,
    rosterRows,
    rosterState: mentionAgentsState,
  });

  /**
   * The option the textarea is announcing, if a palette is open.
   *
   * The textarea keeps focus while ↑↓ move the highlight, so this attribute is
   * the only thing a screen reader can follow: without it the list is visual
   * only. The `@` palette wins when both could be derived, matching the key
   * handler's order (they cannot actually be open together).
   */
  const activeMentionRow = mentionTrigger ? mentionRows[mentionIndex] : undefined;
  const activeDescendant = activeMentionRow
    ? `${mentionListboxId}-${activeMentionRow.id}`
    : visibleSuggestions.length > 0 && visibleSuggestions[selectedIndex]
      ? `${slashListboxId}-${selectedIndex}`
      : undefined;
  // `aria-activedescendant` is only meaningful when the textarea also owns the
  // listbox the option lives in, so the same choice names it here.
  const activeListboxId = activeMentionRow
    ? mentionListboxId
    : visibleSuggestions.length > 0
      ? slashListboxId
      : undefined;

  /**
   * The persistent strip under the input, and why it is not optional.
   *
   * A tag that addresses nobody is silent by construction: the server resolves
   * an unknown handle to nothing rather than to a near match, so the message
   * goes out and nobody is called. Previewing that before send is the only point
   * at which the operator can still fix it.
   */
  const tagStatus = useMemo(() => {
    if (countMentionTokens(input) === 0) return null;
    return parseMentions(input, rosterHandles(mentionAgents), departmentRoleIndex(mentionAgents));
  }, [input, mentionAgents]);

  /**
   * Server-side mention preview for group rooms.
   *
   * In a group chat (`roomName` provided), the server owns the authoritative
   * resolution — it has the room's roster, the member departments for `@role:`,
   * and the fan-out ceiling. The client mirror is used only for DMs (`threadId`
   * without `roomName`), where no server-side role index exists.
   */
  // One landing per draft: the answer is kept with the input it describes, so
  // "loading" is derived below rather than written synchronously from the
  // effect (which also made the effect re-run on its own loading flag).
  const [serverPreview, setServerPreview] = useState<{
    input: string;
    status: MentionPreviewResponse | null;
    error: string | null;
  } | null>(null);
  const mentionTokenCount = countMentionTokens(input);
  const serverPreviewLoading =
    roomName !== null && mentionTokenCount > 0 && serverPreview?.input !== input;
  const serverTagStatus = serverPreview?.input === input ? serverPreview.status : null;
  const serverPreviewError = serverPreview?.input === input ? serverPreview.error : null;

  useEffect(() => {
    if (!roomName || countMentionTokens(input) === 0) return;
    let cancelled = false;
    previewMentions(roomName, input, currentUserHandle ?? undefined)
      .then((res) => {
        if (!cancelled) setServerPreview({ input, status: res, error: null });
      })
      .catch((err: unknown) => {
        if (!cancelled) setServerPreview({ input, status: null, error: errMsg(err) });
      });
    return () => {
      cancelled = true;
    };
  }, [roomName, input, currentUserHandle]);

  /** The authoritative status: server in a room, client mirror in a DM. */
  const authoritativeStatus = roomName ? serverTagStatus : tagStatus;

  /**
   * The palette header's one-line state.
   *
   * Three states, and the third is the one a picker usually gets wrong: a
   * failed roster read must say so. Rendering "no agents available" after a read
   * that failed is a claim about the fleet that nothing measured.
   */
  const mentionHeaderNote = (() => {
    if (mentionAgentsState === "loading") return "Reading the bot roster…";
    if (mentionAgentsState === "unavailable") {
      return mentionAgentsError
        ? `Bot roster unavailable — ${mentionAgentsError}. Nothing can be tagged from this list.`
        : "Bot roster unavailable — nothing can be tagged from this list.";
    }
    return null;
  })();

  /** What an empty result means, which differs by roster state and query. */
  const mentionEmptyNote = (() => {
    if (mentionHeaderNote) return null;
    if (mentionAgents.length === 0) {
      return "The bot roster is empty, so there is nothing to tag. Add a bot in the Bots view first.";
    }
    return `No bot matches ${mentionTrigger?.kind ? `@${mentionTrigger.kind}:` : ""}${mentionTrigger?.query || "—"} exactly. A tag must name a real bot handle; use @role: for a whole department.`;
  })();

  // Model grouping and the effective-list fallback live with the chip
  // (`components/chat/composer/ComposerModelChip.tsx`) and `lib/model-menu.ts`,
  // so this component only wires the data through.

  // Both resets below are derived from a draft/caret change, so they happen
  // during render (React's "state from props" pattern) instead of in effects
  // that would paint once with the previous selection.
  const [lastPaletteInput, setLastPaletteInput] = useState(input);
  if (lastPaletteInput !== input) {
    setLastPaletteInput(input);
    // Reopen on a token we did not just fill in ourselves. A bare `/` clears
    // the record, because from an empty token every command is reachable again
    // and a stale completion must not silence the whole palette.
    if (input.startsWith("/") && palette.prefix !== completedToken) {
      setIsDismissed(false);
    }
    setSelectedIndex(0);
  }

  /**
   * Re-open the `@` picker whenever the caret re-enters a token.
   *
   * A sticky dismissal would mean one `Escape` silenced `@` for the rest of the
   * draft — and an `Escape` pressed at the end of a sentence, with no palette
   * open, would disarm a token the operator had not finished typing.
   */
  const [lastMentionEdit, setLastMentionEdit] = useState({ input, caret });
  if (lastMentionEdit.input !== input || lastMentionEdit.caret !== caret) {
    setLastMentionEdit({ input, caret });
    if (findMentionAtCaret(input, caret)) {
      setMentionDismissed(false);
    }
    setMentionIndex(0);
  }

  useEffect(() => {
    if (textareaRef.current) {
      textareaRef.current.style.height = "auto";
      textareaRef.current.style.height = `${Math.min(textareaRef.current.scrollHeight, 200)}px`;
    }
  }, []);

  const selectCommand = (cmd: PaletteCommand) => {
    // A click can land while the draft already carries arguments. Completing
    // the command must never rewrite that line to the bare command, because
    // the arguments would vanish without a trace (D-24). Keep the line as the
    // operator typed it; only a single-token draft is completed.
    const next = hasSlashArguments(input) ? input : `${cmd.command} `;
    setInput(next);
    setCompletedToken(next.trim());
    setIsDismissed(true);
    textareaRef.current?.focus();
  };

  /** Put the caret where `applyMention` says it belongs, after React commits. */
  const placeCaret = useCallback((position: number) => {
    setCaret(position);
    // The value has not rendered yet inside this event, so setting
    // `selectionStart` synchronously would be overwritten by the commit.
    window.setTimeout(() => {
      const node = textareaRef.current;
      if (!node) return;
      node.focus();
      try {
        node.setSelectionRange(position, position);
      } catch {
        /* a detached textarea is not worth failing the insertion over */
      }
    }, 0);
  }, []);

  /**
   * Commit one tag.
   *
   * The switch mode is a separate, deliberate effect rather than a silent side
   * effect of insertion: tagging an agent and re-pointing the whole conversation
   * at it are different decisions, so the picker offers them as different rows.
   * Both write the identical token, which means a switch that failed to apply
   * leaves a tag the operator can still see and correct.
   */
  const selectMention = useCallback(
    (row: MentionRow) => {
      if (row.refusal) return;
      const trigger = findMentionAtCaret(input, caret);
      if (!trigger) return;
      const applied = applyMention(input, trigger, row);
      setInput(applied.text);
      setMentionDismissed(true);
      if (row.mode === "switch" && row.switchHandle && onMentionSwitchAgent) {
        onMentionSwitchAgent(row.switchHandle);
      }
      placeCaret(applied.caret);
    },
    [input, caret, onMentionSwitchAgent, setInput, placeCaret],
  );

  /**
   * Keep the highlighted row inside the visible window.
   *
   * Only runs on keyboard navigation: `block: "nearest"` is a no-op when the row
   * is already on screen, so this cannot yank the list around while the
   * operator is typing a filter.
   */
  useEffect(() => {
    if (visibleSuggestions.length === 0) return;
    const node = paletteListRef.current?.querySelector<HTMLElement>(
      `[data-palette-index="${selectedIndex}"]`,
    );
    node?.scrollIntoView({ block: "nearest" });
  }, [selectedIndex, visibleSuggestions]);

  // Paste images/files straight from the clipboard (screenshots, copied files).
  const handlePaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(e.clipboardData?.files || []).filter(
      (f) => f.type.startsWith("image/") || f.size > 0,
    );
    if (files.length > 0 && onPasteFiles) {
      e.preventDefault();
      onPasteFiles(files);
    }
    // Plain text + URLs paste normally into the textarea.
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    setCaret(e.currentTarget.selectionStart ?? input.length);

    // The `@` palette is checked first because it is the one that can be open
    // mid-sentence. A value holding both can only be a `/` command with a space
    // in it, which already closed the `/` palette, so this order never has to
    // choose between two open palettes.
    if (mentionRows.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setMentionIndex((prev) => (prev + 1) % mentionRows.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setMentionIndex((prev) => (prev - 1 + mentionRows.length) % mentionRows.length);
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
        e.preventDefault();
        const row = mentionRows[mentionIndex];
        if (row && !row.refusal) selectMention(row);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setMentionDismissed(true);
        return;
      }
    }

    if (visibleSuggestions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((prev) => (prev + 1) % visibleSuggestions.length);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex(
          (prev) => (prev - 1 + visibleSuggestions.length) % visibleSuggestions.length,
        );
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
        e.preventDefault();
        // A draft carrying arguments is a command LINE, not a token to
        // complete: accepting a row would rewrite it to the bare command and
        // discard the arguments, so the line never ran (D-24). Enter submits
        // it intact; Tab keeps it and closes the palette instead of stripping.
        if (hasSlashArguments(input)) {
          if (e.key === "Enter") onSubmit();
          else setIsDismissed(true);
          return;
        }
        // The list is re-derived from the draft on every keystroke, so a stale
        // index must not throw mid-draft and swallow the operator's Enter.
        const row = visibleSuggestions[selectedIndex];
        if (row) selectCommand(row);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setIsDismissed(true);
        return;
      }
    }

    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      // A busy run must not swallow Enter: the host queues ordinary messages,
      // and slash lines still reach it so it can report that the shortcut
      // could not run. Empty input stays a no-op.
      if (input.trim()) onSubmit();
    }
  };

  /**
   * Whether the overflow tray is expanded.
   *
   * The composer's advanced controls (APEX, reasoning effort, worker capacity,
   * the advisory plan) live here so the core row stays message, attach, voice
   * and send. A disclosure rather than a floating menu because the controls it
   * hosts are popovers themselves.
   */
  const [overflowOpen, setOverflowOpen] = useState(false);

  return (
    <div className="w-full max-w-4xl mx-auto p-3 relative">
      {/* `@` Agent Tag Palette.

          Opens mid-sentence, which `/` cannot, so it derives from the caret
          rather than from the start of the value. It renders its own honest
          states — loading, unreadable roster, no matches, a disclosed hidden
          count, and a refused row carrying the reason it cannot be used. A
          picker that quietly shows nothing is indistinguishable from a fleet
          with no agents. */}
      {mentionTrigger && (
        <div className="absolute bottom-full mb-2 left-3 right-3 bg-popover border border-border rounded-xl elev-3 overflow-hidden z-50 motion-safe:animate-in motion-safe:fade-in motion-safe:slide-in-from-bottom-2 motion-reduce:animate-none dur-fast">
          <div className="flex items-center justify-between px-3 py-1.5 border-b border-border/60 bg-muted/40 text-[11px] font-medium text-muted-foreground">
            <div className="flex items-center gap-1.5">
              <AtSign className="size-3.5 text-primary" />
              <span>Tag a bot</span>
              <span className="hidden sm:inline font-normal text-muted-foreground/70">
                · agent personas live in Agents
              </span>
            </div>
            <span>↑↓ to navigate • Tab or Enter to tag • Esc to dismiss</span>
          </div>

          {mentionHeaderNote && (
            <div className="px-3 py-2 border-b border-border/60 bg-muted/30 text-[11px] text-muted-foreground">
              {mentionHeaderNote}
            </div>
          )}

          {mentionEmptyNote && (
            <div className="px-3 py-3 border-b border-border/60 bg-muted/30 text-[11px] text-muted-foreground">
              {mentionEmptyNote}
            </div>
          )}

          <div className="max-h-64 overflow-y-auto p-1" role="listbox" aria-label="Tag a bot">
            {sections.map((section) => (
              <fieldset
                key={section.id}
                aria-label={section.label}
                className="m-0 min-w-0 border-0 p-0 mb-1 last:mb-0"
              >
                <div
                  aria-hidden="true"
                  className="flex items-center gap-1.5 px-2 pt-1.5 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground/70"
                >
                  {section.icon}
                  <span>{section.label}</span>
                </div>
                {section.rows.map(({ row, index }) => {
                  const disabled = row.refusal !== null;
                  return (
                    <button
                      key={row.id}
                      id={`${mentionListboxId}-${row.id}`}
                      type="button"
                      role="option"
                      aria-selected={index === mentionIndex}
                      aria-disabled={disabled || undefined}
                      disabled={disabled}
                      onClick={() => selectMention(row)}
                      title={row.refusal || `Insert ${row.token}`}
                      className={`w-full text-left px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 ${
                        disabled
                          ? "opacity-55 cursor-not-allowed"
                          : index === mentionIndex
                            ? "bg-accent text-accent-foreground"
                            : "hover:bg-muted/60"
                      }`}
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <span className="size-6 shrink-0 rounded-full bg-muted/70 text-[11px] font-semibold flex items-center justify-center">
                          {(row.avatar || row.title || "?").trim().slice(0, 1).toUpperCase() || "?"}
                        </span>
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span className="text-xs font-medium truncate">{row.title}</span>
                            {row.status && row.status !== "active" && (
                              <span className="text-[9px] uppercase tracking-wider px-1 py-px rounded bg-muted/80 text-muted-foreground font-semibold shrink-0">
                                {row.status}
                              </span>
                            )}
                          </div>
                          <div className="text-[10.5px] text-muted-foreground truncate max-w-sm">
                            {row.refusal || row.subtitle}
                          </div>
                        </div>
                      </div>
                      <span
                        className={`text-[11px] font-mono px-1.5 py-0.5 rounded shrink-0 ${
                          row.mode === "switch"
                            ? "bg-primary/15 text-primary"
                            : "bg-muted/80 text-muted-foreground"
                        }`}
                      >
                        {row.badge}
                      </span>
                    </button>
                  );
                })}
              </fieldset>
            ))}
          </div>

          {mentionFilter && mentionFilter.hidden > 0 && (
            <div className="px-3 py-1.5 border-t border-border/60 bg-muted/40 text-[10.5px] text-muted-foreground">
              {mentionFilter.hidden} more tag{mentionFilter.hidden === 1 ? "" : "s"} matched — keep
              typing to narrow the list.
            </div>
          )}
        </div>
      )}

      {/* Slash Command Suggestions Palette */}
      {visibleSuggestions.length > 0 && (
        <div className="absolute bottom-full mb-2 left-3 right-3 bg-popover border border-border rounded-xl elev-3 overflow-hidden z-50 motion-safe:animate-in motion-safe:fade-in motion-safe:slide-in-from-bottom-2 motion-reduce:animate-none dur-fast">
          <div className="flex items-center justify-between px-3 py-1.5 border-b border-border/60 bg-muted/40 text-[11px] font-medium text-muted-foreground">
            <div className="flex items-center gap-1.5">
              <Terminal className="size-3.5 text-primary" />
              <span>Master Slash Commands</span>
              {/* The headline is the dispatchable count, never the catalogued
                  total presented as usable. When the registry read failed the
                  list is the 16-row built-in fallback, so counts would claim
                  a health nobody measured — the fallback says so instead. */}
              <span className="font-normal">
                {registryUnavailable
                  ? "built-in fallback — registry unavailable"
                  : commandCatalogEnabled === false
                    ? "command catalog disabled on the Gateway"
                    : `${runnableCount} runnable of ${listedCount} listed`}
              </span>
            </div>
            <div className="flex items-center gap-2">
              <label className="flex items-center gap-1 font-normal cursor-pointer">
                <input
                  type="checkbox"
                  checked={runnableOnly}
                  onChange={(e) => setRunnableOnly(e.target.checked)}
                  className="size-3"
                  aria-label="Show only commands the registry reports as runnable"
                />
                <span>runnable only</span>
              </label>
              <span>Use ↑↓ to navigate • Tab to select • Esc to dismiss</span>
            </div>
          </div>
          {registryUnavailable && (
            <div className="px-3 py-1.5 border-b border-border/60 bg-destructive/10 text-[11px] text-destructive">
              {registryUnavailable} — showing the built-in commands only.
            </div>
          )}
          <div
            ref={paletteListRef}
            className="max-h-80 overflow-y-auto p-1 divide-y divide-border/20"
            role="listbox"
            aria-label="Slash commands"
          >
            {visibleSuggestions.map((cmd, idx) => (
              <button
                key={cmd.command}
                id={`${slashListboxId}-${idx}`}
                data-palette-index={idx}
                type="button"
                role="option"
                aria-selected={idx === selectedIndex}
                onClick={() => selectCommand(cmd)}
                className={`w-full text-left px-3 py-2 rounded-lg flex items-center justify-between motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 ${
                  idx === selectedIndex ? "bg-accent text-accent-foreground" : "hover:bg-muted/60"
                }`}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <span className="font-mono text-xs font-semibold text-primary">
                    {cmd.command}
                  </span>
                  <span className="text-[11px] uppercase tracking-wider px-1.5 py-0.5 rounded bg-muted/80 text-muted-foreground font-semibold">
                    {cmd.category}
                  </span>
                  {cmd.hasHandler === false && (
                    <span
                      className="text-[11px] uppercase tracking-wider px-1.5 py-0.5 rounded bg-destructive/15 text-destructive font-semibold shrink-0"
                      title="The registry reports no bound handler, so this row answers 'unimplemented' instead of running"
                    >
                      no handler
                    </span>
                  )}
                  <NonExecutableBadge
                    entry={registryRowByCommand.get(cmd.command.toLowerCase())}
                    catalogEnabled={commandCatalogEnabled}
                  />
                  <span className="text-xs text-muted-foreground truncate max-w-md">
                    {cmd.description}
                  </span>
                </div>
                <ChevronRight className="size-3.5 text-muted-foreground shrink-0 opacity-60" />
              </button>
            ))}
          </div>
          <div className="px-3 py-1.5 border-t border-border/60 bg-muted/40 text-[11px] text-muted-foreground">
            {describePalette(palette)}
            {runnableOnly && hiddenByToggle > 0 && (
              <> · hiding {hiddenByToggle} row(s) the registry reports with no bound handler</>
            )}
          </div>
        </div>
      )}

      {/* The "runnable only" filter hid every match.

          The checkbox lives inside the palette above, so when the filter
          hides the last row the palette unmounts and takes the only control
          that could turn it back off with it. This notice is outside that
          conditional and offers the undo directly. */}
      {runnableOnly && suggestions.length > 0 && visibleSuggestions.length === 0 && (
        <div className="absolute bottom-full mb-2 left-3 right-3 rounded-xl border border-border bg-popover elev-3 px-3 py-2 text-[11px] text-muted-foreground z-50">
          All {suggestions.length} matching command{suggestions.length === 1 ? "" : "s"} are hidden
          by “runnable only”.
          <button
            type="button"
            onClick={() => setRunnableOnly(false)}
            className="ml-1.5 font-semibold text-primary hover:underline"
          >
            Show them
          </button>
        </div>
      )}

      {/* Queued sends (D-14).

          Enter during a run used to do nothing at all. Each chip below is one
          message the operator kept: it is sent when its run settles, and it
          can be cancelled before that. The chip states both facts so a queued
          message never looks like a sent one. */}
      {queuedSends.length > 0 && (
        <ul className="mb-2 space-y-1" aria-label="Queued messages">
          {queuedSends.map((queued) => (
            <li
              key={queued.id}
              className="flex items-center gap-2 rounded-lg border border-primary/30 bg-primary/5 px-2 py-1 text-[11px]"
            >
              <Clock className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
              <span className="shrink-0 font-medium text-primary">Queued</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground" title={queued.text}>
                {queued.text}
              </span>
              <span className="shrink-0 text-muted-foreground/70">
                sends when this run finishes
              </span>
              {onCancelQueuedSend && (
                <button
                  type="button"
                  onClick={() => onCancelQueuedSend(queued.id)}
                  className="rounded p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
                  aria-label={`Cancel queued message: ${queued.text}`}
                  title="Cancel this queued message"
                >
                  <X className="size-3.5" aria-hidden="true" />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}

      {/* The lion companion reads this rect to stay off the composer. Without a
          marked keep-out region the pet's own hit area (`pointer-events: auto`)
          can land on the input and swallow clicks aimed at it.

          `data-dense-controls` adds the invisible 24px hit-area floor to the
          toolbar's icon buttons, which sit at `p-1.5` around a 14px glyph —
          a 22x22 target, under the WCAG 2.5.8 minimum. `elev-2` replaces the
          ad-hoc `elev-1` so the composer sits on the documented elevation
          ladder with the sticky header and the popovers.

          The drag handlers below are a pointer-only convenience: the same
          files are attached through the keyboard-reachable attach control in
          the toolbar, so this container stays a plain div with no role -
          ARIA has no drop-zone role, and inventing one would misdescribe it
          to assistive technology. */}
      <div
        data-lion-pet-keepout=""
        data-dense-controls=""
        className={`rounded-2xl border bg-card elev-2 focus-within:ring-2 focus-within:ring-primary/25 focus-within:border-primary/50 motion-safe:transition-all motion-reduce:transition-none p-2.5 ${
          dragActive ? "border-primary ring-2 ring-primary/30" : "border-border"
        }`}
        onDragEnter={(event) => {
          if (!onPasteFiles || !event.dataTransfer.types.includes("Files")) return;
          event.preventDefault();
          setDragActive(true);
        }}
        onDragOver={(event) => {
          if (!onPasteFiles || !event.dataTransfer.types.includes("Files")) return;
          event.preventDefault();
          setDragActive(true);
        }}
        onDragLeave={() => setDragActive(false)}
        onDrop={(event) => {
          setDragActive(false);
          const files = Array.from(event.dataTransfer.files ?? []);
          if (!onPasteFiles || files.length === 0) return;
          event.preventDefault();
          onPasteFiles(files);
        }}
      >
        {dragActive && (
          <div className="mb-2 rounded-lg border border-dashed border-primary/50 bg-primary/5 px-2 py-1 text-[11px] font-medium text-primary">
            Drop files to attach them to this conversation
          </div>
        )}
        {/* The chips are the composer's only mode authority. The mode chip
            opens the sheet that hosts the complete selector, the swarm
            settings and the runtime worker rows; the model chip is the rich
            menu that used to sit in the toolbar as a bare select. */}
        <div className="flex items-center gap-1.5 flex-wrap px-1 pb-2">
          {projectPicker}
          <ComposerModes
            value={delegationMode}
            onValueChange={(next) => {
              // An `engine:` row opens its own surface instead of changing
              // this run's delegation mode; everything else is a real mode.
              if (next.startsWith("engine:")) openEngine(next);
              else onDelegationModeChange?.(next);
            }}
            swarm={swarmModeEnabled}
            onSwarmChange={(next) => onSwarmModeEnabledChange?.(next)}
            swarmMode={swarmMode}
            onSwarmModeChange={onSwarmModeChange}
            swarmConcurrency={swarmConcurrency}
            onSwarmConcurrencyChange={onSwarmConcurrencyChange}
            swarmAvailable={onSwarmModeEnabledChange !== undefined}
            disabled={isLoading}
            title={delegationTitle}
            selectedLabel={selectedDelegationLabel}
            modeSettings={modeSettings}
          >
            {onDelegationModeChange && (
              <details className="rounded-lg border border-border/60 bg-muted/20 px-2 py-1">
                <summary className="cursor-pointer text-[11px] font-medium text-muted-foreground">
                  Complete selector · runtime workers and failure states
                </summary>
                <div className="space-y-1 pt-1.5">
                  <label className="sr-only" htmlFor="composer-subagent-mode">
                    Subagent mode
                  </label>
                  <select
                    id="composer-subagent-mode"
                    value={delegationMode}
                    disabled={isLoading}
                    onChange={(event) => {
                      const next = event.target.value;
                      // An `engine:` row opens its own surface instead of changing
                      // this run's delegation mode; everything else is a real mode.
                      if (next.startsWith("engine:")) openEngine(next);
                      else onDelegationModeChange(next);
                    }}
                    aria-label="Subagent mode"
                    title={delegationTitle}
                    className={`w-full rounded-lg border border-border/70 bg-muted/60 px-2 py-1.5 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-primary/40 disabled:opacity-50 ${delegationMode !== "off" ? "border-primary/40 text-primary" : "text-muted-foreground"}`}
                  >
                    {/*
                      Grouped, not flat. The three kinds of choice were previously
                      interleaved in one run: how much to delegate (`off`/`auto`),
                      which INTENT to delegate with (`category:*`), and WHICH NAMED
                      WORKER to run (`type:*`). `<optgroup>` separates them without
                      giving up the keyboard and screen-reader behaviour a
                      div-built menu would have to re-earn.

                      `value=""` rows are the two failure answers the Gateway can
                      return for the catalog. They are unreachable by keyboard, so
                      the select's own `value` can never be stranded on one.
                    */}
                    {delegationGroups.map((group) => (
                      <optgroup key={group.id} label={group.label}>
                        {group.options.map((option) => (
                          <option
                            key={`${group.id}:${option.value}`}
                            value={option.value}
                            disabled={option.value === ""}
                          >
                            {optionText(option)}
                          </option>
                        ))}
                      </optgroup>
                    ))}
                    {/*
                      The other engines. Deliberately a separate `<optgroup>` and
                      deliberately NOT delegation modes: the run request carries only
                      `preferred_subagent_type` and `preferred_subagent_category`, so
                      a row claiming to be one would change nothing. These navigate.
                    */}
                    {onDelegationEngineChange &&
                      engineGroups.map((group) => (
                        <optgroup key={group.id} label={group.label}>
                          {chatModesByGroup("multi-agent").map((mode) => {
                            // The catalog owns what the engine is; the live read
                            // still owns whether it can run, so a disabled engine
                            // keeps saying why instead of reading as usable.
                            const row = group.rows.find(
                              (engine) => engineValue(engine) === mode.value,
                            );
                            const hint = row?.unavailable || mode.hint;
                            return (
                              <option
                                key={mode.id}
                                value={mode.value}
                                title={hint || mode.description}
                              >
                                {optionText({
                                  label: mode.label,
                                  hint,
                                  value: mode.value,
                                  detail: mode.description,
                                })}
                              </option>
                            );
                          })}
                        </optgroup>
                      ))}
                  </select>
                </div>
              </details>
            )}
          </ComposerModes>

          {preferenceWriteError && (
            <p role="alert" className="w-full text-[11px] font-medium text-destructive">
              {preferenceWriteError}
            </p>
          )}

          <ComposerModelChip
            models={models}
            selectedModel={selectedModel}
            onSelectModel={onSelectModel}
            providers={freeProviders ?? []}
            refreshing={refreshingFree === true}
            onRefresh={() => {
              void onRefreshFree?.();
            }}
            note={freeNote ?? null}
            readFailed={freeReadError != null}
            onOpenSettings={onOpenModelSettings}
            keyProviders={QUICK_KEY_PROVIDERS}
            onSaveKey={(provider, apiKey) =>
              configureProviderCredentials({ provider, api_key: apiKey })
            }
            onModelsUpdated={onModelsUpdated}
          />
        </div>

        <textarea
          ref={textareaRef}
          value={input}
          onChange={(e) => {
            setInput(e.target.value);
            // Read the caret off the event, not off `input`: this fires after the
            // DOM already holds the new value, so `selectionStart` is the
            // post-insertion position rather than the stale prop.
            setCaret(e.target.selectionStart ?? e.target.value.length);
          }}
          onKeyDown={handleKeyDown}
          onPaste={handlePaste}
          onClick={(e) => setCaret(e.currentTarget.selectionStart ?? 0)}
          onSelect={(e) => setCaret(e.currentTarget.selectionStart ?? 0)}
          onFocus={() => setInputFocused(true)}
          onBlur={() => {
            setInputFocused(false);
            setCaret(textareaRef.current?.selectionStart ?? caret);
          }}
          placeholder={
            isLoading
              ? "A run is active - press Enter to queue your message…"
              : botDisplayName
                ? `Ask ${botDisplayName}… • @ bots`
                : "Ask anything… • / commands • @ bots"
          }
          rows={1}
          aria-label="Message the agent"
          aria-describedby={authoritativeStatus ? "composer-tag-status" : undefined}
          aria-controls={activeListboxId}
          aria-activedescendant={activeDescendant}
          className="w-full resize-none rounded-xl bg-transparent px-3 py-2 text-sm text-foreground placeholder:text-muted-foreground focus:outline-none focus-visible:outline-none focus-visible:ring-0 max-h-48"
        />

        {/* Focus-only legend for the shell shortcuts that are not typing
            keys. The footer keeps the typing legend (/ @ Enter Shift+Enter);
            this strip is what a reader sees the moment the box is active and
            can act on without leaving it. */}
        {inputFocused && (
          <div
            data-composer-shortcuts=""
            className="mx-2 mb-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted-foreground"
          >
            <span>
              <kbd className="rounded bg-muted px-1 font-mono">Ctrl+I</kbd> inspector
            </span>
            <span>
              <kbd className="rounded bg-muted px-1 font-mono">Alt+1…5</kbd> tabs
            </span>
            <span>
              <kbd className="rounded bg-muted px-1 font-mono">Esc</kbd> close
            </span>
          </div>
        )}

        {/* Tag status strip.

            It renders only when the draft actually holds an `@token`, so "no
            tags yet" and "a tag that addresses nobody" never look the same. The
            dead-tag case is the one that matters: the server resolves an unknown
            handle to nothing rather than to a near match, so the message would go
            out and call nobody. Naming the reason is the only point at which the
            operator can still fix it. */}
        {authoritativeStatus && (
          <div
            id="composer-tag-status"
            className="mx-2 mb-1.5 flex items-center gap-2 flex-wrap text-[10.5px]"
          >
            {/* Server preview loading indicator */}
            {roomName && serverPreviewLoading && (
              <span className="inline-flex items-center gap-1 text-muted-foreground/70">
                <Loader2 className="size-3 motion-safe:animate-spin motion-reduce:animate-none" />
                Checking with server…
              </span>
            )}
            {/* Server preview error */}
            {roomName && serverPreviewError && (
              <span className="inline-flex items-center gap-1 text-destructive/70">
                <AlertTriangle className="size-3" />
                Preview failed — {serverPreviewError}
              </span>
            )}
            {authoritativeStatus.unresolved.length > 0 ? (
              <>
                <span className="inline-flex items-center gap-1 text-destructive font-medium">
                  <X className="size-3" />
                  {authoritativeStatus.unresolved.length} tag
                  {authoritativeStatus.unresolved.length === 1 ? "" : "s"} address nobody
                </span>
                {authoritativeStatus.unresolved.slice(0, 3).map((bad) => (
                  <span key={bad.raw} className="text-muted-foreground">
                    <code className="font-mono text-destructive">{bad.raw}</code>{" "}
                    <span className="text-muted-foreground/80">{bad.reason}</span>
                  </span>
                ))}
                {authoritativeStatus.unresolved.length > 3 && (
                  <span className="text-muted-foreground/70">
                    +{authoritativeStatus.unresolved.length - 3} more
                  </span>
                )}
              </>
            ) : (
              <span className="inline-flex items-center gap-1 text-muted-foreground">
                <Check className="size-3 text-primary" />
                {authoritativeStatus.resolvedHandles.length === 1
                  ? `Tagging ${authoritativeStatus.resolvedHandles[0]}`
                  : `Tagging ${authoritativeStatus.resolvedHandles.length} bots`}
                {authoritativeStatus.resolvedHandles.length > 0 && (
                  <span className="text-muted-foreground/70 font-mono">
                    {authoritativeStatus.resolvedHandles.map((h) => `@${h}`).join(" ")}
                  </span>
                )}
              </span>
            )}
            {/* Server source disclosure */}
            {roomName &&
              authoritativeStatus.ok &&
              authoritativeStatus.resolvedHandles.length > 0 && (
                <span className="text-muted-foreground/50 font-mono text-[9px]">via server</span>
              )}
          </div>
        )}

        <div className="flex items-center justify-between pt-2 border-t border-border/40 px-2 mt-1 gap-2">
          <div className="flex items-center gap-1.5 min-w-0 flex-wrap">
            {/* Insert menu — one control for every way to get something into
                the draft. Replaces a paperclip, an image glyph and a code
                glyph in a row: the first two were the *same* button on the
                same unfiltered `<input type="file">`, so "Upload images or
                media" offered `Q3-report.pdf` as readily as a PNG. The rows
                and their `accept` filters live in `lib/insert-menu.ts`, where
                a test pins each filter against the label that claims it. */}
            <InsertMenu
              canUpload={!!onAttach}
              uploading={uploading === true}
              onAttach={onAttach}
              onInsertCode={() => {
                setInput((prev) => (prev ? `${prev}\n\`\`\`\n\n\`\`\`` : "```\n\n```"));
                setTimeout(() => textareaRef.current?.focus(), 50);
              }}
            />

            {onPolish && (
              <button
                type="button"
                onClick={onPolish}
                disabled={!input.trim() || polishing || isLoading}
                className="p-1.5 rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 disabled:opacity-40"
                title={polishing ? "Polishing…" : "Improve my draft with AI"}
                aria-label="Improve draft with AI"
              >
                <Wand2
                  className={`size-4 ${polishing ? "motion-safe:animate-pulse motion-reduce:animate-none text-primary" : ""}`}
                />
              </button>
            )}

            <ComposerVoice
              onTranscript={(text) => {
                setInput((current) => (current ? `${current}\n${text}` : text));
                onDictate?.(text);
                textareaRef.current?.focus();
              }}
              onVoiceTranscript={onVoiceTranscript}
              conversationEnabled={voiceConversationEnabled}
              conversationScopeKey={voiceConversationScopeKey}
              conversationTurnActive={voiceConversationTurnActive}
              resumeConversationToken={voiceResumeToken}
              onConversationStateChange={onVoiceConversationStateChange}
            />
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => setOverflowOpen((open) => !open)}
              aria-expanded={overflowOpen}
              aria-controls="composer-overflow"
              aria-label="More composer controls"
              title="More composer controls"
              className={`rounded-lg p-1.5 motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${overflowOpen ? "bg-muted text-foreground" : "text-muted-foreground hover:bg-muted hover:text-foreground"}`}
            >
              <SlidersHorizontal className="size-4" aria-hidden="true" />
            </button>
            {isLoading ? (
              <button
                type="button"
                onClick={onStop}
                className="size-9 rounded-full bg-destructive text-destructive-foreground flex items-center justify-center hover:opacity-90 motion-safe:transition-opacity motion-reduce:transition-none elev-1 [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11"
                title="Stop generating"
                aria-label="Stop generating"
              >
                <Square className="size-4 fill-current" />
              </button>
            ) : (
              <button
                type="button"
                disabled={!input.trim()}
                onClick={onSubmit}
                className={`inline-flex h-9 items-center justify-center gap-1.5 rounded-full bg-primary text-primary-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 hover:bg-primary/90 disabled:cursor-not-allowed disabled:opacity-40 elev-1 ${swarmModeEnabled ? "px-3.5" : "w-9"}`}
                title={
                  !input.trim()
                    ? "Type a message first"
                    : swarmModeEnabled
                      ? "Send as swarm (Enter)"
                      : "Send message (Enter)"
                }
                aria-label={
                  !input.trim()
                    ? "Send message (type a message first)"
                    : swarmModeEnabled
                      ? "Send as swarm"
                      : "Send message"
                }
              >
                {swarmModeEnabled ? (
                  <>
                    <Layers className="size-4" aria-hidden="true" />
                    <span className="text-xs font-medium">Send as swarm</span>
                  </>
                ) : (
                  <Send className="size-4 -ml-0.5" />
                )}
              </button>
            )}
          </div>
        </div>

        {/*
          The overflow tray.

          A tray rather than a floating menu: APEX and the reasoning picker are
          themselves popovers, and a popover that closed on any outside click
          would dismiss itself the moment the operator clicked inside the nested
          one. Everything advanced stays mounted here, one disclosure away, and
          the trigger reports whether it is expanded.
        */}
        {overflowOpen && (
          <div
            id="composer-overflow"
            className="mt-1 space-y-2 border-t border-border/40 px-2 pt-2"
          >
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Run controls
              </span>
              {delegationMode !== "off" && onSubagentConcurrencyChange && onSubagentTotalChange && (
                <fieldset
                  className="m-0 min-w-0 border-0 p-0 flex items-center gap-1"
                  aria-label="Subagent capacity controls"
                >
                  <label className="sr-only" htmlFor="composer-subagent-concurrency">
                    Concurrent subagents
                  </label>
                  <select
                    id="composer-subagent-concurrency"
                    aria-label="Concurrent subagents"
                    title="Maximum task workers at once; cannot exceed the total delegation cap, and the Gateway may apply a lower process limit"
                    value={subagentConcurrency}
                    disabled={isLoading}
                    onChange={(event) => onSubagentConcurrencyChange(Number(event.target.value))}
                    className="max-w-24 rounded-lg border border-border/70 bg-muted/60 px-2 py-1.5 text-[11px] text-foreground disabled:opacity-50"
                  >
                    {concurrencyOptionsForTotal(subagentTotal).map((count) => (
                      <option key={count} value={count}>
                        {count} at once
                      </option>
                    ))}
                  </select>
                  <label className="sr-only" htmlFor="composer-subagent-total">
                    Total subagents
                  </label>
                  <select
                    id="composer-subagent-total"
                    aria-label="Total subagents"
                    title="Maximum task delegations for this run; lowering this also lowers concurrency when needed, and the Gateway may apply a lower process limit"
                    value={subagentTotal}
                    disabled={isLoading}
                    onChange={(event) => {
                      const total = Number(event.target.value);
                      onSubagentConcurrencyChange(concurrencyForTotal(subagentConcurrency, total));
                      onSubagentTotalChange(total);
                    }}
                    className="max-w-24 rounded-lg border border-border/70 bg-muted/60 px-2 py-1.5 text-[11px] text-foreground disabled:opacity-50"
                  >
                    {[3, 6, 10, 15, 20, 30, 50].map((count) => (
                      <option key={count} value={count}>
                        {count} total
                      </option>
                    ))}
                  </select>
                </fieldset>
              )}
              {onEffortChange && (
                <ReasoningEffortPicker
                  models={models}
                  selectedModel={selectedModel}
                  effort={effort}
                  onEffortChange={onEffortChange}
                  ladder={effortLadder}
                  labels={effortLabels}
                />
              )}
              <ApexModePicker />
            </div>
            {onDelegationModeChange && (
              <DelegationPlanPreview
                draft={input}
                delegationEnabled={delegationMode !== "off"}
                /* Already tri-state: `null` after a failed read, which the plan
                   reports as unknown rather than absent. */
                arena={arenaEnabled}
                childBudget={subagentTotal}
              />
            )}
          </div>
        )}
      </div>
      <div className="text-[11px] text-center text-muted-foreground mt-2">
        {branding.name} • Type{" "}
        <kbd className="px-1 py-0.5 rounded bg-muted text-[11px] font-mono text-foreground">/</kbd>{" "}
        for commands •{" "}
        <kbd className="px-1 py-0.5 rounded bg-muted text-[11px] font-mono text-foreground">@</kbd>{" "}
        to tag a bot •{" "}
        <kbd className="px-1 py-0.5 rounded bg-muted text-[11px] font-mono text-foreground">
          Enter
        </kbd>{" "}
        to send or queue •{" "}
        <kbd className="px-1 py-0.5 rounded bg-muted text-[11px] font-mono text-foreground">
          Shift + Enter
        </kbd>{" "}
        for new line •{" "}
        <kbd className="px-1 py-0.5 rounded bg-muted text-[11px] font-mono text-foreground">?</kbd>{" "}
        for shortcuts
        {dictating && <span className="block text-primary mt-1">Transcribing voice…</span>}
      </div>
    </div>
  );
}
