/**
 * The one guard around a poll mutation.
 *
 * The poll card in the transcript and the row in the Polls tab are two views of
 * the same poll, so both must go through the same action - otherwise a double
 * click (or acting in both places before the first answer lands) sends the vote
 * twice and the second answer silently overwrites the first. This factory owns
 * that exactly-once rule: one in-flight call per poll, and a duplicate reports
 * that it did not run instead of firing the transport again.
 *
 * Dependency-free so `messages-polls-files-details.test.mjs` can drive it with
 * a stub transport.
 */

export interface PollActionTransport<P> {
  vote: (
    room: string,
    pollId: string,
    choice: number,
    voter: string,
  ) => Promise<P | null>;
  close: (room: string, pollId: string, actor: string) => Promise<P | null>;
}

export type PollActionResult<P> =
  | { ran: true; poll: P | null }
  /** `busy`: the same poll already has a call in flight, so nothing ran. */
  | { ran: false; reason: "busy" };

export interface PollActions<P> {
  vote: (
    room: string,
    pollId: string,
    choice: number,
    voter: string,
  ) => Promise<PollActionResult<P>>;
  close: (
    room: string,
    pollId: string,
    actor: string,
  ) => Promise<PollActionResult<P>>;
  /** Whether one poll already has a call in flight. */
  isBusy: (pollId: string) => boolean;
}

export function createPollActions<P>(
  transport: PollActionTransport<P>,
): PollActions<P> {
  const inFlight = new Set<string>();

  const run = async (
    pollId: string,
    call: () => Promise<P | null>,
  ): Promise<PollActionResult<P>> => {
    if (inFlight.has(pollId)) return { ran: false, reason: "busy" };
    inFlight.add(pollId);
    try {
      return { ran: true, poll: await call() };
    } finally {
      inFlight.delete(pollId);
    }
  };

  return {
    vote: (room, pollId, choice, voter) =>
      run(pollId, () => transport.vote(room, pollId, choice, voter)),
    close: (room, pollId, actor) =>
      run(pollId, () => transport.close(room, pollId, actor)),
    isBusy: (pollId) => inFlight.has(pollId),
  };
}
