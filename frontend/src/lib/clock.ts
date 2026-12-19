// One shared 1-second heartbeat for every wall-clock display in the app.
//
// Six components used to own their own `setInterval(1000)`: a mounted view
// could run five or six timers, each waking the main thread and re-rendering
// its owner, and two clocks showing the same wall time could disagree by up
// to a second. This module owns exactly one interval while at least one
// listener is subscribed, and every listener receives the same timestamp.
import { useEffect, useState } from "react";

type Listener = (now: number) => void;

const listeners = new Set<Listener>();
let timer: ReturnType<typeof setInterval> | null = null;
let current = Date.now();

function tick(): void {
  current = Date.now();
  // Snapshot: a listener may unsubscribe while being called.
  for (const listener of Array.from(listeners)) listener(current);
}

/** Subscribe to the shared second tick; returns the unsubscribe. */
export function subscribeClock(listener: Listener): () => void {
  listeners.add(listener);
  if (timer === null) {
    current = Date.now();
    timer = setInterval(tick, 1000);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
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
