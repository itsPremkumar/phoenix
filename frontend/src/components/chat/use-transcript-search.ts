/**
 * Transcript search wiring.
 *
 * Responsibility: the search bar's open/query/current-hit state, the hits
 * derived from the messages on screen, and the Ctrl/Cmd+F shortcut. The query
 * is deferred before the match scan runs, so typing stays responsive while a
 * long transcript is searched: the bar renders the immediate query and the
 * hit list catches up one render later.
 *
 * The transcript window that reveals a hit stays in ChatView because it also
 * follows scrolling; this module owns only the search half.
 */
import { useDeferredValue, useEffect, useMemo, useState } from "react";
import {
  findTranscriptMatches,
  toSearchable,
} from "@/lib/transcript-search";
import type { TranscriptMatch } from "@/lib/transcript-search";
import type { ChatMessage } from "@/types/chat";

export interface TranscriptSearch {
  /** Whether the search bar is shown. */
  open: boolean;
  /** The query as typed. */
  query: string;
  setQuery: (query: string) => void;
  /** Hits for the deferred query, in transcript order. */
  matches: TranscriptMatch[];
  /** The hit the index currently points at. */
  current: TranscriptMatch | null;
  /** `current`'s position in `matches`. */
  currentIndex: number;
  openSearch: () => void;
  closeSearch: () => void;
  stepSearch: (direction: 1 | -1) => void;
}

export function useTranscriptSearch(messages: ChatMessage[]): TranscriptSearch {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);

  // Typing must stay responsive: the scan walks every message and is allowed
  // to lag one render behind the keystroke.
  const deferredQuery = useDeferredValue(query);

  // Transcript search hits, derived from the messages on screen.
  // A new prompt clears the bar: hits belong to the transcript
  // that produced them, not to whatever arrives next.
  const matches = useMemo(
    () =>
      open
        ? findTranscriptMatches(messages.map(toSearchable), deferredQuery)
        : [],
    [messages, open, deferredQuery],
  );
  const current =
    matches.length > 0
      ? (matches[
          ((index % matches.length) + matches.length) % matches.length
        ] ?? null)
      : null;
  const currentIndex = current
    ? matches.findIndex((m) => m.messageId === current.messageId)
    : -1;

  /** Step the current hit and scroll it into view. */
  const stepSearch = (direction: 1 | -1) => {
    if (matches.length === 0) return;
    const next = (index + direction + matches.length) % matches.length;
    setIndex(next);
    const target = matches[next];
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
  // (No mount effect: `index` already starts at 0, and the open/close paths
  // below reset it when the list actually changes.)

  const openSearch = () => setOpen(true);

  const closeSearch = () => {
    setOpen(false);
    setQuery("");
    setIndex(0);
  };

  // Ctrl/Cmd+F opens transcript search - except while typing in a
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
      setOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return {
    open,
    query,
    setQuery,
    matches,
    current,
    currentIndex,
    openSearch,
    closeSearch,
    stepSearch,
  };
}
