/**
 * How much of a chat transcript is rendered.
 *
 * The transcript renders every message of the open thread, which grows without
 * bound on long threads. The window keeps the DOM to the most recent messages
 * while staying honest about history:
 *
 * - appending at the bottom advances the window, so the DOM stays bounded;
 * - while the operator is scrolled up reading history, nothing above the
 *   viewport is removed (a removal would shift the text under the cursor);
 * - a search hit is always rendered, because `stepSearch` can only scroll to a
 *   `[data-message-id]` element that exists in the DOM;
 * - "Show earlier" reveals one chunk and pins the window, so an append does not
 *   undo the reveal;
 * - switching threads resets everything.
 *
 * The start is never greater than `initialStart(total)`: the window may show
 * more than the default, never less.
 */

/** Messages rendered when a thread opens. */
export const INITIAL = 60;
/** Messages revealed by one "Show earlier" press. */
export const CHUNK = 40;

/** The window memory for one thread. `start` is the first rendered index. */
export interface TranscriptWindowState {
  threadId: string | null;
  start: number;
  /** The operator revealed older messages; appends must not undo that. */
  pinned: boolean;
}

export interface TranscriptWindowInput {
  threadId: string | null;
  /** Current message count of the thread. */
  total: number;
  /** Index of the current search hit, or null when the bar is closed. */
  hitIndex: number | null;
  /** The transcript scroller is above the live tail. */
  scrolledUp: boolean;
  /** The operator pressed "Show earlier" this step. */
  reveal?: boolean;
}

/** Keep an index inside `[0, total]` (a start may equal the length: empty tail). */
export function clampStart(start: number, total: number): number {
  return Math.max(0, Math.min(start, Math.max(0, total)));
}

/** First index of the default window for a thread of `total` messages. */
export function initialStart(total: number, initial: number = INITIAL): number {
  return Math.max(0, total - initial);
}

/** One "Show earlier" press: back by one chunk, never before the first message. */
export function revealEarlier(start: number, chunk: number = CHUNK): number {
  return Math.max(0, start - chunk);
}

/** Lower the start so `index` is rendered; a null index changes nothing. */
export function ensureIndexVisible(
  start: number,
  index: number | null,
  total: number,
): number {
  const clamped = clampStart(start, total);
  return index === null ? clamped : Math.min(clamped, Math.max(0, index));
}

/** Next window state from the previous one. Pure: same input, same output. */
export function nextWindowState(
  previous: TranscriptWindowState,
  input: TranscriptWindowInput,
): TranscriptWindowState {
  const { threadId, total, hitIndex, scrolledUp, reveal = false } = input;
  if (previous.threadId !== threadId) {
    return {
      threadId,
      start: ensureIndexVisible(initialStart(total), hitIndex, total),
      pinned: false,
    };
  }
  let { start, pinned } = previous;
  if (reveal) {
    start = revealEarlier(start);
    pinned = true;
  }
  // At the live tail the window follows the default; while reading history it
  // stays where it is.
  if (!pinned && !scrolledUp) start = initialStart(total);
  // Never hide more than the default window (also clamps a shrunk thread).
  start = Math.min(start, initialStart(total));
  return { threadId, start: ensureIndexVisible(start, hitIndex, total), pinned };
}

/** Label for the "Show earlier" control; null when the whole thread is shown. */
export function earlierLabel(start: number, chunk: number = CHUNK): string | null {
  if (start <= 0) return null;
  const count = Math.min(chunk, start);
  return `Show ${count} earlier message${count === 1 ? "" : "s"}`;
}
