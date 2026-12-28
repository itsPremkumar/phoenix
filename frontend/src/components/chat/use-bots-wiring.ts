/**
 * Bots wiring: roster refresh, the Agents workspace toggle and specialist
 * selection.
 *
 * Responsibility: keep the bot roster fresh, switch the Bots view between the
 * Agents workspace and the classic gallery, and route every agent pick (the
 * sidebar and a @ tag) through one selection path that re-scopes history and
 * projects to that bot's space. A failed roster read is carried as its reason,
 * never folded into an empty fleet.
 */
import type { Dispatch, SetStateAction } from "react";
import type { BotProfile } from "@/types/bots";
import type { ChatMessage, Thread } from "@/types/chat";
import type { ThreadMeta } from "@/lib/history-store";
import { setThreadMeta } from "@/lib/history-store";
import { fetchBotsResult } from "@/lib/bots";
import { writeServerPreference } from "@/lib/preferences";
import { errMsg } from "@/lib/http";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { ThreadGoal, TokenUsage } from "@/lib/threads-ext";
import {
  useAgentMentions,
  type AgentMentions,
} from "@/components/chat/use-agent-mentions";
import { clearDraftChatState } from "@/components/chat/use-draft-scope";

export interface BotsWiringOptions {
  /** The loaded roster. */
  bots: BotProfile[];
  /** True while the first roster read is in flight. */
  botsLoading: boolean;
  /** The roster read's failure reason, or null. */
  botsError: string | null;
  /** The specialist this chat runs on, if one is selected. */
  activeBot: BotProfile | null;
  setBots: Dispatch<SetStateAction<BotProfile[]>>;
  setBotsLoading: Dispatch<SetStateAction<boolean>>;
  setBotsError: Dispatch<SetStateAction<string | null>>;
  setActiveBot: Dispatch<SetStateAction<BotProfile | null>>;
  setInspectedBot: Dispatch<SetStateAction<BotProfile | null>>;
  setBotsTab: Dispatch<SetStateAction<"profiles" | "ops">>;
  setAgentsWorkspaceV2: Dispatch<SetStateAction<boolean>>;
  threads: Thread[];
  /** Owner of a thread: server metadata first, local meta fallback. */
  threadOwner: (thread: Thread) => string | null;
  /** The committed local thread metadata cache, keyed by thread id. */
  localThreadMetaRef: { current: Record<string, ThreadMeta> };
  /** Archive a local write and report its failure; true when it landed. */
  persistLocalHistory: (
    operation: () => Promise<void>,
    failureMessage: string,
  ) => Promise<boolean>;
  /** Invalidate an in-flight run and stop voice before navigating. */
  stopVoiceForNavigation: () => void;
  setActiveThreadId: Dispatch<SetStateAction<string | null>>;
  setMessages: Dispatch<SetStateAction<ChatMessage[]>>;
  setGoalText: Dispatch<SetStateAction<string | null>>;
  setGoalDetails: Dispatch<SetStateAction<ThreadGoal | null>>;
  setGoalReadError: Dispatch<SetStateAction<string | null>>;
  setUsage: Dispatch<SetStateAction<TokenUsage | null>>;
  setSuggestions: Dispatch<SetStateAction<string[]>>;
  /** Clears the visible request error; the moved handlers only ever clear it. */
  setRequestError: (next: null) => void;
  setPendingProjectId: Dispatch<SetStateAction<string | null>>;
  setView: (
    next: WorkspaceView,
    explicit?: Readonly<Record<string, string>>,
  ) => void;
  flash: (message: string) => void;
}

export interface BotsWiring extends AgentMentions {
  /** Pick a specialist and scope history + projects to its space. */
  rememberBot: (bot: BotProfile | null) => void;
  /** Start a fresh chat with `bot`. */
  handleChatWithBot: (bot: BotProfile) => void;
  /** Re-read the roster, keeping the activity projection. */
  refreshBots: () => Promise<void>;
  /** Switch the Bots view between the Agents workspace and the classic gallery. */
  setAgentsWorkspaceMode: (enabled: boolean) => void;
}

export function useBotsWiring({
  bots,
  botsLoading,
  botsError,
  activeBot,
  setBots,
  setBotsLoading,
  setBotsError,
  setActiveBot,
  setInspectedBot,
  setBotsTab,
  setAgentsWorkspaceV2,
  threads,
  threadOwner,
  localThreadMetaRef,
  persistLocalHistory,
  stopVoiceForNavigation,
  setActiveThreadId,
  setMessages,
  setGoalText,
  setGoalDetails,
  setGoalReadError,
  setUsage,
  setSuggestions,
  setRequestError,
  setPendingProjectId,
  setView,
  flash,
}: BotsWiringOptions): BotsWiring {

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
  };

  // Composer tag palette: roster reduction, readability and tag selection.
  const { mentionAgents, mentionAgentsState, switchAgentFromTag } =
    useAgentMentions({
      bots,
      botsLoading,
      botsError,
      selectAgent: rememberBot,
      flash,
    });

  return {
    rememberBot,
    handleChatWithBot,
    mentionAgents,
    mentionAgentsState,
    switchAgentFromTag,
    refreshBots,
    setAgentsWorkspaceMode,
  };
}
