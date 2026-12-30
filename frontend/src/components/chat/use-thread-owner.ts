/**
 * Thread owner and the active-bot restore.
 *
 * Responsibility: resolve which specialist a conversation belongs to - server
 * metadata first, the local archive as the fallback - and restore that
 * specialist when the open thread or the roster changes. The owner helper
 * reads the asynchronous local metadata cache during render on purpose: it is
 * a cache, not state, and mirroring it into state would add a render per cache
 * write. The restore effect keeps the just-committed draft's bot selected
 * through its first turn.
 */

import type { Dispatch, SetStateAction } from "react";
import { useEffect } from "react";
import type { ThreadMeta } from "@/lib/history-store";
import type { BotProfile } from "@/types/bots";
import type { Thread } from "@/types/chat";

export interface ThreadOwnerOptions {
  /** The open conversation, or null for an unsent draft. */
  activeThreadId: string | null;
  /** The loaded roster the owner name resolves against. */
  bots: BotProfile[];
  /** The conversation list carrying server-owned bot names. */
  threads: Thread[];
  setActiveBot: Dispatch<SetStateAction<BotProfile | null>>;
  /** The committed local thread metadata cache, keyed by thread id. */
  localThreadMetaRef: { current: Record<string, ThreadMeta> };
}

/** The owner resolver the roster filter and the bot wiring share. */
export interface ThreadOwner {
  /** Owner of a thread: server metadata first, local meta fallback. */
  threadOwner: (thread: Thread) => string | null;
}

export function useThreadOwner({
  activeThreadId,
  bots,
  threads,
  setActiveBot,
  localThreadMetaRef,
}: ThreadOwnerOptions): ThreadOwner {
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
  }, [activeThreadId, bots, threads]);
  /** Owner of a thread: server metadata first, local meta fallback.
   *
   * The fallback reads `localThreadMetaRef` during render on purpose. The ref
   * is an asynchronous cache: it is filled from the local archive and server
   * reads in effects that already schedule their own renders, and from event
   * handlers that set state in the same turn. Mirroring it into state would
   * add a render - and a `setState` inside those effects - for every cache
   * write, while the next real render already reads the same value from the
   * ref. The render-time consumers are the roster scope filter and the owner
   * label below; everything else reads the ref from callbacks or effects.
   * There is no existing state that carries this owner: the server `Thread`
   * record and the local `ThreadMeta` store are separate by design, so a
   * thread assigned to a bot locally has no `botName` in `threads` until the
   * server records it.
   */
  const threadOwner = (thread: Thread): string | null => {
    if (thread.botName) return thread.botName;
    return localThreadMetaRef.current[thread.thread_id]?.botName || null;
  };
  return { threadOwner };
}
