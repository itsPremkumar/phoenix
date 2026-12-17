/**
 * Single-flight and liveness coordination for per-thread reads.
 *
 * WHY THIS EXISTS. Every consumer of the open conversation reads the server on
 * its own: the history probe, the goal strip, the run watcher, the batch board
 * and the token-usage read all key off the same thread id. React StrictMode
 * mounts each effect twice in development, so a deep link to a thread the
 * server no longer has issued the same 404 twice per endpoint (and the run
 * watcher's retry-on-failure added more) before the first 404 handler could
 * clear the selection.
 *
 * This module centralises the three decisions:
 *
 *  - `read()` is single-flight per (operation, thread): concurrent callers
 *    share one request instead of fanning out. A caller may pass the
 *    generation (reload epoch) it belongs to: a read never joins an older
 *    generation, so a reload issued while an older read is still in flight
 *    starts its own request instead of applying the older response.
 *  - once the server has answered a thread-scoped read with a verdict about
 *    the id - HTTP 400 (malformed) or 404 (no such thread) - `markGone()`
 *    remembers it: later reads reject with `ThreadGoneError` without touching
 *    the network, so the recovery is quiet instead of a retry loop.
 *  - `claimRecovery()` makes the UI recovery itself run once, however many
 *    effect instances observed the verdict.
 *
 * A failure that is not a verdict about the id is never remembered: 401/403
 * describe the session, 5xx and transport errors an outage, so the in-flight
 * entry is dropped as soon as the request settles and the next caller retries.
 * A successful read is not cached either - only the concurrent callers share
 * it - because reopening a thread must show the server's current history.
 */

/** One confirmed-unusable thread verdict, thrown instead of issuing a read. */
export class ThreadGoneError extends Error {
  readonly threadId: string;

  constructor(threadId: string) {
    super(`Thread ${threadId} is not a usable thread on the server.`);
    this.name = "ThreadGoneError";
    this.threadId = threadId;
  }
}

export interface ThreadReads {
  /**
   * Run `task` once for every concurrent caller of the same
   * (operation, thread) generation. Rejects with `ThreadGoneError` without
   * calling `task` when the thread was already confirmed missing.
   *
   * `generation` is the caller's reload epoch (default 0: no epoch). A read
   * joins an in-flight read of the same or a newer generation; a read of an
   * older generation starts its own request and becomes the one later callers
   * join. The superseded promise still settles for its original callers, whose
   * own staleness guards discard it.
   */
  read<T>(
    operation: string,
    threadId: string,
    task: () => Promise<T>,
    generation?: number,
  ): Promise<T>;
  /** Whether the server already delivered a verdict that this thread is unusable. */
  isGone(threadId: string): boolean;
  /** Remember a confirmed-unusable thread so no consumer queries it again. */
  markGone(threadId: string): void;
  /**
   * Claim the one UI recovery for a thread: true only for the first caller, so
   * two effect instances that both observed the verdict clear and flash once.
   */
  claimRecovery(threadId: string): boolean;
  /** Drop the verdict and the recovery claim after an explicit navigation. */
  forget(threadId: string): void;
}

interface InFlightRead {
  /** The reload epoch the shared request was started for. */
  generation: number;
  promise: Promise<unknown>;
}

export function createThreadReads(): ThreadReads {
  const inFlight = new Map<string, InFlightRead>();
  const gone = new Set<string>();
  const recovered = new Set<string>();

  return {
    read<T>(
      operation: string,
      threadId: string,
      task: () => Promise<T>,
      generation = 0,
    ): Promise<T> {
      if (gone.has(threadId)) return Promise.reject(new ThreadGoneError(threadId));
      const key = `${operation}\u0000${threadId}`;
      const existing = inFlight.get(key);
      // An in-flight read of the same or a newer generation already answers
      // this one; an older one must not be applied by a reloaded consumer.
      if (existing && existing.generation >= generation) return existing.promise as Promise<T>;
      const promise: Promise<T> = task().finally(() => {
        // Identity check: a read started after this one settled must not be
        // evicted by this cleanup.
        if (inFlight.get(key)?.promise === promise) inFlight.delete(key);
      });
      inFlight.set(key, { generation, promise });
      return promise;
    },
    isGone(threadId: string): boolean {
      return gone.has(threadId);
    },
    markGone(threadId: string): void {
      gone.add(threadId);
    },
    claimRecovery(threadId: string): boolean {
      if (recovered.has(threadId)) return false;
      recovered.add(threadId);
      return true;
    },
    forget(threadId: string): void {
      gone.delete(threadId);
      recovered.delete(threadId);
    },
  };
}

/**
 * Whether an HTTP status is a verdict about the thread id itself.
 *
 * 404 means the server has no such thread; 400 means the id is not usable at
 * all (malformed). Both are permanent answers for this id, so consumers stop
 * reading it and recover once. 401/403 are about the session, and 5xx or a
 * missing status is an outage: those stay transient and are retried.
 */
export function isUnusableThreadStatus(status: number | null | undefined): boolean {
  return status === 400 || status === 404;
}

/**
 * HTTP status carried by an API error, or null.
 *
 * `http.ts` throws `ApiError` with a numeric `status`, and `api-client.ts`
 * throws `ApiClientError` with the same field. Read structurally so this
 * helper serves both without importing either, and so a plain `Error` is
 * honestly "no status" rather than a guessed one.
 */
export function httpStatusOf(error: unknown): number | null {
  if (typeof error !== "object" || error === null) return null;
  const status = (error as { status?: unknown }).status;
  return typeof status === "number" ? status : null;
}
