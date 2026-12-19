// A bounded, least-recently-used record for per-key caches.
//
// `roomMsgs` in the Messages workspace keeps one transcript per room the
// operator has opened. Without a bound that map grows for the whole life of
// the window - a local desktop agent is never reloaded - so the cache keeps at
// most `limit` entries and drops the least recently used one first.
//
// "Used" is insert-or-touch: writing an existing key moves it to the newest
// position instead of leaving it where it was first inserted. That is what
// lets the room on screen survive every eviction - selecting it re-touches it.

/** How many rooms' transcripts the Messages workspace keeps cached. */
export const DEFAULT_ROOM_CACHE_LIMIT = 20;

/**
 * Insert `value` under `key` (re-touching an existing key) and evict the
 * oldest entries past `limit`.
 *
 * LRU order is the record's own key order, oldest first, so the returned
 * object is always freshly built: the input is never mutated, which keeps
 * React state updates pure.
 *
 * Keys must be ordinary identifier-like strings (room names): JS property
 * order always places integer-like keys first, so a numeric key could not
 * carry its true recency.
 */
export function boundedRecord<T>(
  record: Readonly<Record<string, T>>,
  key: string,
  value: T,
  limit: number,
): Record<string, T> {
  const max = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 0;
  if (max === 0) return {};
  // Drop the old position first: assigning over an existing property keeps
  // its original order, and a stale position is exactly what LRU must not do.
  const entries = Object.entries(record).filter(([k]) => k !== key);
  entries.push([key, value]);
  return Object.fromEntries(entries.slice(Math.max(0, entries.length - max)));
}
