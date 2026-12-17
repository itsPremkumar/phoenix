/**
 * The composer's send queue: the state machine behind "Enter while a run is
 * active".
 *
 * WHY A QUEUE. Pressing Enter during a run used to do nothing at all - the
 * keystroke was swallowed with no row, no notice and no way to tell whether the
 * message had been sent. The draft now moves to a visible queue instead, and
 * exactly one item is handed to the send path each time a run settles.
 *
 * THE TWO PROPERTIES THIS MODULE EXISTS TO KEEP:
 *
 *   * **never lost** - an item leaves the queue only in `takeNextQueuedSend`,
 *     the same synchronous call that names it for dispatch. A blank message is
 *     refused at enqueue rather than queued as an empty chip.
 *   * **never duplicated** - `enqueueQueuedSend` ignores an id it already
 *     holds, and taking an item removes it, so a second settle cannot dispatch
 *     the same message again.
 *
 * Thread binding is deliberate: a message typed in one conversation is not
 * silently sent into whichever conversation happens to be open when the run
 * settles. It waits for its own chat. An item queued with no thread id (a
 * brand-new chat) belongs to whatever chat the run settles in.
 *
 * Pure by design: no React, no storage, no clock. The shell owns the effect
 * that calls `takeNextQueuedSend` after `isLoading` falls; this module owns the
 * transitions that effect must not get wrong.
 */

/** One message kept from a busy run. */
export interface QueuedSend {
  /** Stable identity; the same id can never enter the queue twice. */
  id: string;
  /** The message text, trimmed at enqueue. */
  text: string;
  /** The conversation it was typed in; `null` for a brand-new chat. */
  threadId: string | null;
}

export interface QueuedSendState {
  /** FIFO order: the head is the next dispatch candidate. */
  pending: QueuedSend[];
}

export function emptyQueuedSends(): QueuedSendState {
  return { pending: [] };
}

/**
 * Append a message, unless it is blank or its id is already queued.
 *
 * The duplicate check is by id, not text: an operator may legitimately send the
 * same sentence twice, but one id is one message. Returning the same state
 * object for a refused insert keeps React from re-rendering for a no-op.
 */
export function enqueueQueuedSend(
  state: QueuedSendState,
  item: QueuedSend,
): QueuedSendState {
  const text = item.text.trim();
  if (!text) return state;
  if (state.pending.some((queued) => queued.id === item.id)) return state;
  return { pending: [...state.pending, { ...item, text }] };
}

/** Drop one message. Unknown ids are a no-op, not an error. */
export function cancelQueuedSend(
  state: QueuedSendState,
  id: string,
): QueuedSendState {
  const pending = state.pending.filter((queued) => queued.id !== id);
  return pending.length === state.pending.length ? state : { pending };
}

/** The next message dispatchable into `threadId`, in FIFO order. */
export function nextQueuedSend(
  state: QueuedSendState,
  threadId: string | null,
): QueuedSend | null {
  return (
    state.pending.find((queued) => queued.threadId === threadId) ??
    // A message queued in a brand-new chat has no thread id yet; it belongs to
    // whatever chat the run settles in.
    state.pending.find((queued) => queued.threadId === null) ??
    null
  );
}

/**
 * Take the next dispatchable message out of the queue.
 *
 * Removal happens in the same call that names it, so two settles cannot both
 * dispatch the same message: the second call sees the queue without it. The
 * caller hands `next.text` to the send path - which checks its own admission
 * conditions before its first await - so a taken item is never silently lost
 * either.
 */
export function takeNextQueuedSend(
  state: QueuedSendState,
  threadId: string | null,
): { state: QueuedSendState; next: QueuedSend | null } {
  const next = nextQueuedSend(state, threadId);
  if (!next) return { state, next: null };
  return { state: cancelQueuedSend(state, next.id), next };
}
