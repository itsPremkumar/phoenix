/**
 * Poll arithmetic, draft validation and the transcript timeline merge.
 *
 * Polls are room entities, not chat messages: the Gateway keeps them in their
 * own durable list with their own ids and timestamps. The transcript therefore
 * places them among the messages by `created_at` instead of pretending a poll
 * is a message kind, and the card turns `votes` into counts and percentages in
 * one place both the transcript and the Polls tab render.
 *
 * Pure and dependency-free so every rule here is driven by a test
 * (`messages-polls-files-details.test.mjs`).
 */

/** The fields the card arithmetic reads; `RoomPoll` satisfies this. */
export interface PollLike {
  id: string;
  options: readonly string[];
  votes: Readonly<Record<string, number>>;
  closed: boolean;
}

/** One option as the card renders it. */
export interface PollOptionRow {
  index: number;
  label: string;
  count: number;
  percent: number;
  /** The operator voted for this option. */
  mine: boolean;
}

/** Everything a poll card states about one poll. */
export interface PollCardView {
  status: "open" | "closed";
  /** Whether voting is still offered. */
  open: boolean;
  total: number;
  rows: PollOptionRow[];
}

/** One voter, one choice: the number of distinct voters. */
export function pollTotalVotes(poll: Pick<PollLike, "votes">): number {
  return Object.keys(poll.votes).length;
}

/**
 * The operator's own choice, or `null` when they did not vote.
 *
 * A stored choice that is not an integer inside the option range is not a
 * vote this build can render (the options may have changed server-side), so it
 * is reported as no vote rather than highlighting a row that does not exist.
 */
export function pollYourVote(
  poll: Pick<PollLike, "options" | "votes">,
  voter: string,
): number | null {
  const choice = poll.votes[voter];
  if (typeof choice !== "number" || !Number.isInteger(choice)) return null;
  if (choice < 0 || choice >= poll.options.length) return null;
  return choice;
}

/** A rounded share of the voters; no voters is 0%, never a division by zero. */
export function pollPercent(count: number, total: number): number {
  if (!Number.isFinite(count) || !Number.isFinite(total) || total <= 0) return 0;
  const percent = Math.round((count / total) * 100);
  return Math.min(100, Math.max(0, percent));
}

export function pollStatus(poll: Pick<PollLike, "closed">): "open" | "closed" {
  return poll.closed ? "closed" : "open";
}

/** A closed poll is results-only: voting and closing are both gone. */
export function canVote(poll: Pick<PollLike, "closed">): boolean {
  return !poll.closed;
}

export function pollOptionRows(poll: PollLike, voter: string): PollOptionRow[] {
  const total = pollTotalVotes(poll);
  const mine = pollYourVote(poll, voter);
  const choices = Object.values(poll.votes);
  return poll.options.map((label, index) => {
    const count = choices.filter((choice) => choice === index).length;
    return {
      index,
      label,
      count,
      percent: pollPercent(count, total),
      mine: mine === index,
    };
  });
}

/** The one answer the card renders: status, total and per-option results. */
export function pollCardView(poll: PollLike, voter: string): PollCardView {
  return {
    status: pollStatus(poll),
    open: canVote(poll),
    total: pollTotalVotes(poll),
    rows: pollOptionRows(poll, voter),
  };
}

/* -- creation drafts ------------------------------------------------------ */

export const POLL_MIN_OPTIONS = 2;
export const POLL_MAX_OPTIONS = 10;

export type PollDraftResult =
  | { ok: true; question: string; options: string[] }
  | { ok: false; reason: string };

/**
 * Validate and normalize a draft before any client is called.
 *
 * The server refuses a blank question and fewer than two options; refusing the
 * same shapes here is what keeps an invalid draft from becoming a request at
 * all. Blank option fields are dropped (the form starts with two empty ones),
 * and duplicates are refused because two identical choices make a vote
 * ambiguous.
 */
export function validatePollDraft(
  question: string,
  options: readonly string[],
): PollDraftResult {
  const trimmedQuestion = question.trim();
  if (!trimmedQuestion) {
    return { ok: false, reason: "Ask a question before creating the poll." };
  }
  const cleaned = options.map((option) => option.trim()).filter(Boolean);
  if (cleaned.length < POLL_MIN_OPTIONS) {
    return { ok: false, reason: "A poll needs at least two options." };
  }
  if (cleaned.length > POLL_MAX_OPTIONS) {
    return {
      ok: false,
      reason: `A poll can have at most ${POLL_MAX_OPTIONS} options.`,
    };
  }
  if (new Set(cleaned).size !== cleaned.length) {
    return { ok: false, reason: "Poll options must be distinct." };
  }
  return { ok: true, question: trimmedQuestion, options: cleaned };
}

export type PollSubmitResult<P> =
  | { ok: true; poll: P }
  | { ok: false; reason: string };

/**
 * Validate, then create exactly once.
 *
 * The create callback is only reached for a valid draft, so the caller's
 * "was anything created" question is answered by this one function rather than
 * by the form's own copy of the rules.
 */
export async function submitPollDraft<P>(
  question: string,
  options: readonly string[],
  create: (question: string, options: string[]) => Promise<P>,
): Promise<PollSubmitResult<P>> {
  const draft = validatePollDraft(question, options);
  if (!draft.ok) return draft;
  return { ok: true, poll: await create(draft.question, draft.options) };
}

/* -- transcript timeline -------------------------------------------------- */

/** What placing a poll needs from it: an id and, ideally, a stamp. */
export interface PollTime {
  id: string;
  created_at?: string | null | undefined;
}

/** One transcript row: a grouped run of messages, or a poll card. */
export type PollTimelineItem<R, P> =
  | { kind: "run"; key: string; run: R }
  | { kind: "poll"; key: string; poll: P };

function timeOf(value: string | null | undefined): number | null {
  if (!value) return null;
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? null : parsed;
}

/**
 * Merge polls into a transcript by timestamp, without re-ordering messages.
 *
 * Messages keep the server's order and are grouped by the injected `group`
 * (the transcript's own run grouping), so a poll between two rows of one
 * author visibly breaks that run - it is a different thing on screen. A poll
 * is placed before the first message newer than it; a poll older than every
 * loaded message leads, one newer than all of them trails, and a poll with no
 * readable stamp is placed at the end rather than guessed into the history.
 */
export function interleavePollRuns<
  T extends { at: string | null },
  R,
  P extends PollTime,
>(
  messages: readonly T[],
  polls: readonly P[],
  group: (messages: readonly T[]) => R[],
): Array<PollTimelineItem<R, P>> {
  const ordered = polls
    .map((poll, position) => ({
      poll,
      position,
      at: timeOf(poll.created_at),
    }))
    .sort((a, b) => {
      if (a.at === null && b.at === null) return a.position - b.position;
      if (a.at === null) return 1;
      if (b.at === null) return -1;
      return a.at - b.at || a.position - b.position;
    });

  const timeline: Array<PollTimelineItem<R, P>> = [];
  let segment: T[] = [];
  let next = 0;

  const flush = () => {
    if (segment.length === 0) return;
    for (const run of group(segment)) {
      timeline.push({ kind: "run", key: `run-${timeline.length}`, run });
    }
    segment = [];
  };

  for (const message of messages) {
    const at = timeOf(message.at);
    while (next < ordered.length) {
      const entry = ordered[next];
      if (!entry) break;
      // An untimed message cannot order a poll: only a measured time places it.
      if (at === null) break;
      if (entry.at === null || entry.at > at) break;
      flush();
      timeline.push({
        kind: "poll",
        key: `poll-${entry.poll.id}`,
        poll: entry.poll,
      });
      next += 1;
    }
    segment.push(message);
  }
  flush();

  // Everything after the last message (newer polls, and any poll without a
  // readable stamp) keeps its honest place at the end of the loaded history.
  for (; next < ordered.length; next += 1) {
    const entry = ordered[next];
    if (!entry) continue;
    timeline.push({
      kind: "poll",
      key: `poll-${entry.poll.id}`,
      poll: entry.poll,
    });
  }
  return timeline;
}
