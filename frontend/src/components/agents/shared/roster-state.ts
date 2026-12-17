/**
 * The agent roster sidebar's read states.
 *
 * A refresh that fails over a roster we already hold is not the same fact as a
 * first read that fails: the first leaves the roster unknown, the second leaves
 * a known (if ageing) list. Collapsing both into one error box throws away the
 * last good answer - the operator loses the roster because a refresh blipped.
 * This module keeps the two apart so the sidebar can name the failure AND keep
 * showing the snapshot it is talking about.
 */

export type RosterReadState<T> =
  /** No snapshot yet: `reason` is null while the first read is in flight. */
  | { kind: "unknown"; reason: string | null }
  /** A snapshot exists; `staleError` is the refresh failure over it, if any. */
  | { kind: "ready"; snapshot: T; agentCount: number; staleError: string | null };

/**
 * Decide what the sidebar knows.
 *
 * `snapshot` is the last successful read (or null before the first one),
 * `agentCount` reads its row count, and `readError` is the last read's failure
 * reason. The snapshot travels back in the ready state so the caller renders
 * the same value the decision was made from.
 */
export function rosterReadState<T>(
  snapshot: T | null,
  agentCount: (snapshot: T) => number,
  readError: string | null,
): RosterReadState<T> {
  if (snapshot === null) return { kind: "unknown", reason: readError };
  return {
    kind: "ready",
    snapshot,
    agentCount: agentCount(snapshot),
    staleError: readError,
  };
}
