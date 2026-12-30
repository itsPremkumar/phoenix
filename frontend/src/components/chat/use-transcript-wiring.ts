/**
 * Transcript and model-picker wiring.
 *
 * Responsibility: own the rendered transcript window (its remembered start and
 * pin, the search hit that must stay visible, and the render-time advance),
 * the transcript/end refs auto-follow scrolls, and the server-declared effort
 * ladder the composer's picker reads. The shell keeps the render tree; this
 * hook keeps the state and derivations that feed it.
 */

import type { Dispatch, SetStateAction } from "react";
import { useRef, useState } from "react";
import {
  type TranscriptFollow,
  useTranscriptFollow,
} from "@/components/chat/use-transcript-follow";
import type { TranscriptSearch } from "@/components/chat/use-transcript-search";
import { FALLBACK_LABELS, FALLBACK_LADDER } from "@/lib/reasoning-effort";
import {
  ensureIndexVisible,
  initialStart,
  nextWindowState,
  type TranscriptWindowState,
} from "@/lib/transcript-window";
import type { ChatMessage } from "@/types/chat";

export interface TranscriptWiringOptions {
  /** The visible transcript: the window and search index derive from it. */
  messages: ChatMessage[];
  /** The open conversation, so a window recorded for another thread is ignored. */
  activeThreadId: string | null;
  /** Search state: the current hit must always be inside the window. */
  search: TranscriptSearch;
}

export interface TranscriptWiring extends TranscriptFollow {
  /** Anchor at the end of the transcript, for auto-follow scrolling. */
  messagesEndRef: { current: HTMLDivElement | null };
  /** The transcript scroller the follow hook reads. */
  transcriptRef: { current: HTMLDivElement | null };
  /** The first message index the transcript renders this pass. */
  windowStart: number;
  /** Reveal earlier messages: pins the window and moves its start. */
  setWindowState: Dispatch<SetStateAction<TranscriptWindowState>>;
  /** The effort ladder and labels the Gateway declared, for the composer. */
  effortLadder: readonly string[];
  effortLabels: Readonly<Record<string, string>>;
  /** The bootstrap writes the declared ladder back here. */
  setEffortLadder: Dispatch<SetStateAction<readonly string[]>>;
  setEffortLabels: Dispatch<SetStateAction<Readonly<Record<string, string>>>>;
}

export function useTranscriptWiring({
  messages,
  activeThreadId,
  search,
}: TranscriptWiringOptions): TranscriptWiring {
  // The rendered transcript window (see lib/transcript-window). Kept as state
  // so a reveal pins it and a thread switch resets it; the render derives the
  // effective start, so a stale entry never slices the wrong thread.
  const [windowState, setWindowState] = useState<TranscriptWindowState>({
    threadId: null,
    start: 0,
    pinned: false,
  });
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  /**
   * The canonical effort ladder and its labels, as declared by the server. The
   * fallbacks are the same seven rungs; a degraded read must still render a
   * working picker, so this is never left empty.
   */
  const [effortLadder, setEffortLadder] = useState<readonly string[]>(FALLBACK_LADDER);
  const [effortLabels, setEffortLabels] =
    useState<Readonly<Record<string, string>>>(FALLBACK_LABELS);
  // Auto-follow and the "Latest" pill are wired in their own module: following
  // is armed on mount, disarmed only by a real scroll away from the bottom, and
  // re-armed by the pill.
  const { scrolledUp, handleTranscriptScroll, jumpToLatest } = useTranscriptFollow({
    transcriptRef,
    messagesEndRef,
    messages,
  });

  // The current hit's index in the message list, for the transcript window.
  const hitIndex = search.current
    ? messages.findIndex((m) => m.id === search.current?.messageId)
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
  // Advance the remembered window during render (the documented way to adjust
  // state from props/state): bounded at the live tail, frozen while the
  // operator reads history, always covering a search hit. `nextWindowState` is
  // idempotent for one input, so the immediate re-render settles.
  const nextWindow = nextWindowState(windowState, {
    threadId: activeThreadId,
    total: messages.length,
    hitIndex: hitIndex >= 0 ? hitIndex : null,
    scrolledUp,
  });
  if (
    nextWindow.threadId !== windowState.threadId ||
    nextWindow.start !== windowState.start ||
    nextWindow.pinned !== windowState.pinned
  ) {
    setWindowState(nextWindow);
  }
  return {
    messagesEndRef,
    transcriptRef,
    scrolledUp,
    handleTranscriptScroll,
    jumpToLatest,
    windowStart,
    setWindowState,
    effortLadder,
    effortLabels,
    setEffortLadder,
    setEffortLabels,
  };
}
