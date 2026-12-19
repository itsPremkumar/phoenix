/**
 * Transcript auto-follow and "Latest" pill wiring.
 *
 * Responsibility: decide whether the transcript sticks to the live tail,
 * remember that across renders, and expose the two interactions that change it
 * (a reader scrolling, and the pill jumping back). Following is armed on mount
 * and disarmed only by an actual scroll away from the bottom, so a streaming
 * answer never fights a reader who scrolled up to re-read its start.
 */
import { useEffect, useRef, useState } from "react";

export interface TranscriptFollow {
  /** Whether the reader has scrolled away from the live tail. */
  scrolledUp: boolean;
  /** Scroll handler for the transcript scroller. */
  handleTranscriptScroll: () => void;
  /** Scroll back to the live tail and re-arm auto-follow. */
  jumpToLatest: () => void;
}

export function useTranscriptFollow({
  transcriptRef,
  messagesEndRef,
}: {
  transcriptRef: { current: HTMLDivElement | null };
  messagesEndRef: { current: HTMLDivElement | null };
}): TranscriptFollow {
  const stickToBottomRef = useRef(true);
  const jumpScrollRef = useRef(true);
  // Mirrors `stickToBottomRef` as renderable state so the "Latest" pill can
  // appear exactly when auto-follow disarmed.
  const [scrolledUp, setScrolledUp] = useState(false);

  useEffect(() => {
    stickToBottomRef.current = true;
    jumpScrollRef.current = true;
  }, []);

  // Opening a conversation jumps rather than gliding through its whole
  // history; `prefers-reduced-motion` is checked here because this scroll is
  // issued from JavaScript, which the global stylesheet rule cannot reach.
  useEffect(() => {
    if (!stickToBottomRef.current) return;
    const reduce =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const behavior: ScrollBehavior =
      reduce || jumpScrollRef.current ? "auto" : "smooth";
    messagesEndRef.current?.scrollIntoView({ behavior });
    jumpScrollRef.current = false;
  }, [messagesEndRef]);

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

  const jumpToLatest = () => {
    stickToBottomRef.current = true;
    setScrolledUp(false);
    messagesEndRef.current?.scrollIntoView({ behavior: "auto" });
  };

  return { scrolledUp, handleTranscriptScroll, jumpToLatest };
}
