/**
 * Composer @-mention plumbing.
 *
 * Responsibility: reduce the roster to what a tag needs, report whether that
 * roster is actually readable, and route a tag selection through the same
 * agent-selection path as the sidebar. The roster is the single source - this
 * hook never invents a status or model the server did not report, and an
 * unreadable roster is `unavailable`, not an empty fleet.
 */
import { useCallback, useMemo } from "react";
import type { BotProfile } from "@/types/bots";
import type { MentionAgent } from "@/lib/agent-mentions";

export interface AgentMentionsOptions {
  /** The loaded roster. */
  bots: BotProfile[];
  /** True while the first roster read is in flight. */
  botsLoading: boolean;
  /** The roster read's failure reason, or null. */
  botsError: string | null;
  /** The same selection path the sidebar uses (ChatView's `rememberBot`). */
  selectAgent: (bot: BotProfile | null) => void;
  flash: (message: string) => void;
}

export interface AgentMentions {
  /** Roster rows reduced to what a tag needs. */
  mentionAgents: MentionAgent[];
  /** `loading` is not folded into `ready`: nobody has answered yet. */
  mentionAgentsState: "loading" | "ready" | "unavailable";
  /** Make `handle` the agent this chat runs on, from a `@` tag. */
  switchAgentFromTag: (handle: string) => void;
}

export function useAgentMentions({
  bots,
  botsLoading,
  botsError,
  selectAgent,
  flash,
}: AgentMentionsOptions): AgentMentions {
  /**
   * Roster rows reduced to what a tag needs.
   *
   * `normalizeBot` already guarantees `name`, `role` and `department` are
   * strings, so nothing here invents a value. `status` stays null when the
   * server did not report one rather than becoming a fabricated lifecycle
   * word; `model` stays null when the server did not report one rather than
   * becoming a fabricated model name.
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
   * palette answering "no agents available" during the first read would claim
   * an empty fleet before anyone asked the server.
   */
  const mentionAgentsState: "loading" | "ready" | "unavailable" = botsLoading
    ? "loading"
    : botsError
      ? "unavailable"
      : "ready";

  /**
   * Make `handle` the agent this chat runs on, from a `@` tag.
   *
   * Reuses `selectAgent`, so a tag switch and a sidebar pick take the same path
   * - including re-scoping history to that agent's conversations. A handle the
   * roster did not report is refused with a disclosure rather than switching
   * to a profile nobody loaded.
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
      selectAgent(target);
      flash(`This chat now runs on ${target.display_name || target.name}.`);
    },
    [bots, flash, selectAgent],
  );

  return { mentionAgents, mentionAgentsState, switchAgentFromTag };
}
