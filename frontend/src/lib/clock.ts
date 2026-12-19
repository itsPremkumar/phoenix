// One shared 1-second heartbeat for every wall-clock display in the app.
//
// Six components used to own their own `setInterval(1000)`: a mounted view
// could run five or six timers, each waking the main thread and re-rendering
// its owner, and two clocks showing the same wall time could disagree by up
// to a second. This module owns exactly one interval while at least one
// listener is subscribed, and every listener receives the same timestamp.
//
// The heartbeat follows the window: while the document is hidden nothing can
// see it, so the interval is cleared, and the moment the window is shown again
// every listener gets an immediate tick before the cadence resumes. Durations
// are derived from timestamps, so that catch-up tick is all a resumed view
// needs to be correct - no subscriber sees a clock that lagged the hidden
// period.
import { useEffect, useState } from "react";
import { followVisibility } from "./visibility";

type Listener = (now: number) => void;

const listeners = new Set<Listener>();
let stopFollowing: (() => void) | null = null;
let current = Date.now();

function tick(): void {
  current = Date.now();
  // Snapshot: a listener may unsubscribe while being called.
  for (const listener of Array.from(listeners)) listener(current);
}

function start(): void {
  if (stopFollowing !== null || listeners.size === 0) return;
  current = Date.now();
  // `window` rather than the bare global: the app's timer is the DOM one
  // (returns a numeric id), not whatever a test runner's global exposes.
  stopFollowing = followVisibility(() => window.setInterval(tick, 1000), tick);
}

/** Subscribe to the shared second tick; returns the unsubscribe. */
export function subscribeClock(listener: Listener): () => void {
  listeners.add(listener);
  start();
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0 || stopFollowing === null) return;
    stopFollowing();
    stopFollowing = null;
  };
}

/** The last emitted wall-clock time, so a first render shows a fresh value. */
export function clockNow(): number {
  return current;
}

/** Re-render the caller once per second while mounted. */
export function useClock(): number {
  const [now, setNow] = useState(clockNow);
  useEffect(() => subscribeClock(setNow), []);
  return now;
}
