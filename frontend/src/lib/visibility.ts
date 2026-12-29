/**
 * Run an interval only while the document is visible.
 *
 * A backgrounded window cannot show a poll's result, so the interval is
 * cleared while the document is hidden instead of waking the main thread to
 * fetch and re-render unseen. Becoming visible again runs `onShow` first - the
 * immediate catch-up that keeps the view from waiting out a stale period - and
 * then restarts the interval.
 *
 * `start` creates the interval and returns its id; `onShow` performs the one
 * read that makes the view current. Both hosts are injectable so the behaviour
 * is driven in tests without a browser.
 *
 * The teardown clears the interval it currently owns and removes the listener
 * with the same reference it added, so a StrictMode replay
 * (setup -> cleanup -> setup) leaves exactly one of each. It is also safe to
 * call from inside `onShow`: the restart is skipped once released.
 */

/** The slice of `document` the visibility-aware interval depends on. */
export interface VisibilityHost {
  readonly hidden: boolean;
  addEventListener(type: "visibilitychange", listener: () => void): void;
  removeEventListener(type: "visibilitychange", listener: () => void): void;
}

/** The slice of `window` timers the visibility-aware interval depends on. */
export interface IntervalHost {
  setInterval(handler: () => void, delay: number): number;
  clearInterval(id: number): void;
}

/** Start `start`'s interval only while `host` is visible; returns the teardown. */
export function followVisibility(
  start: () => number,
  onShow: () => void,
  host: VisibilityHost = document,
  timers: IntervalHost = window,
): () => void {
  let stopped = false;
  let timer: number | null = null;
  const begin = () => {
    if (stopped || host.hidden) return;
    timer = start();
  };
  const onVisibilityChange = () => {
    if (timer !== null) {
      timers.clearInterval(timer);
      timer = null;
    }
    if (stopped || host.hidden) return;
    onShow();
    // `onShow` may release this subscription (a view that unmounts on its own
    // catch-up read); `begin` re-reads `stopped` so a released interval is
    // never restarted.
    begin();
  };
  host.addEventListener("visibilitychange", onVisibilityChange);
  begin();
  return () => {
    if (stopped) return;
    stopped = true;
    if (timer !== null) timers.clearInterval(timer);
    timer = null;
    host.removeEventListener("visibilitychange", onVisibilityChange);
  };
}

/** Read immediately, then keep refreshes on a visibility-aware interval. */
export function pollWhileVisible(
  readNow: () => void,
  refreshOnShow: () => void,
  periodMs: number,
  host: VisibilityHost = document,
  timers: IntervalHost = window,
): () => void {
  readNow();
  return followVisibility(
    () => timers.setInterval(refreshOnShow, periodMs),
    refreshOnShow,
    host,
    timers,
  );
}
