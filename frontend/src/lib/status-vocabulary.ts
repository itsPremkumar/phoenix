/**
 * The one status vocabulary every status renderer speaks.
 *
 * Three surfaces used to answer "what is this status?" differently: the shared
 * `StatusBadge` collapsed *any* unrecognised value to "not reported" (which
 * claims the server sent nothing when it did send something), the bot detail
 * badge kept the raw value with a marker, and the agent dot could not represent
 * an unknown value at all - it looked up a class map and rendered `undefined`.
 *
 * The rule here is the honest one, in one place:
 * - nothing reported -> "not reported" (an absence, neutral);
 * - a value in the caller's vocabulary -> its human name when there is one;
 * - anything else -> the server's own word, verbatim, in the neutral tone.
 *   A status this build has never heard of is still a real answer from the
 *   server, and snapping it to a nearby state would invent information.
 */

/** The agent status vocabulary, in reading order. */
export const AGENT_STATUSES = [
  "online",
  "busy",
  "attention",
  "error",
  "offline",
  "paused",
] as const;

/** Every status this build knows how to name for an agent. */
export type KnownStatus = (typeof AGENT_STATUSES)[number];

/** Human wording for every known agent status. */
export const STATUS_LABELS: Record<KnownStatus, string> = {
  online: "Online",
  busy: "Busy",
  attention: "Needs attention",
  error: "Error",
  offline: "Offline",
  paused: "Paused",
};

/**
 * Whether `value` is one of the known agent statuses.
 *
 * `Object.hasOwn` rather than `in`: `"toString" in STATUS_LABELS` is true and
 * would render a function where a status name belongs.
 */
export function isKnownStatus(value: string): value is KnownStatus {
  return Object.hasOwn(STATUS_LABELS, value);
}

/** What a status string means once it has been read. */
export interface StatusReading {
  /** The text to render. */
  label: string;
  /** The value exactly as reported, or `null` when nothing was reported. */
  reported: string | null;
  /** True only when `reported` is a value in the caller's vocabulary. */
  known: boolean;
}

/**
 * Read one status string against a vocabulary the caller owns.
 *
 * `labels` renames known values only; an unrecognised value is never renamed,
 * because this build has no authority to name it.
 */
export function readStatus(
  value: string | null | undefined,
  known: readonly string[],
  labels: Readonly<Partial<Record<string, string>>> = {},
): StatusReading {
  const text = value?.trim();
  if (!text) return { label: "not reported", reported: null, known: false };
  if (!known.includes(text)) return { label: text, reported: text, known: false };
  return { label: labels[text] ?? text, reported: text, known: true };
}

/** Read one agent status: the shared six, with their human names. */
export function readAgentStatus(value: string | null | undefined): StatusReading {
  return readStatus(value, AGENT_STATUSES, STATUS_LABELS);
}
