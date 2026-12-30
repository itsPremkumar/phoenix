"use client";

import { useCallback, useEffect, useRef } from "react";

/**
 * Owned notice timer for the many sections with a transient `notice` state.
 *
 * The old pattern scheduled a bare `setTimeout` on every flash: two notices
 * inside the window meant the first timer extinguished the second early, and a
 * timer could call `setState` after unmount. One owned handle fixes both.
 */
export function useNoticeTimer(
  setNotice: (value: string | null) => void,
  delayMs = 4000,
): { flash: (message: string) => void; clear: () => void } {
  const timerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    },
    [],
  );

  const clear = useCallback(() => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = null;
    setNotice(null);
  }, [setNotice]);

  const flash = useCallback(
    (message: string) => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      setNotice(message);
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        setNotice(null);
      }, delayMs);
    },
    [delayMs, setNotice],
  );

  return { flash, clear };
}
