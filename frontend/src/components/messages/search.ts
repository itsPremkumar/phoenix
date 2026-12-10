// Search as a mode: the pure matching, grouping and state rules behind the
// Messages workspace's search results panel.
//
// While a query is active the conversation body is replaced by the panel, so
// these rules decide every claim it makes: which rows match, which groups they
// land in, and whether the panel is loading, failed, empty or showing results.
// The counts it renders are the lengths of the arrays returned below - never a
// number minted beside them.
//
// No imports with runtime values: `messages-search-mode.test.mjs` transpiles
// this file and evaluates it with a `require` that throws, so an accidental
// import is a test failure rather than a second implementation drifting here.

/** Where a message hit opens: a group room, a direct thread or a link peer. */
export type SearchTarget =
  | { kind: "group"; name: string }
  | { kind: "dm"; peer: string }
  | { kind: "link"; remote: string };

/** One loaded message, normalized for search. */
export interface SearchableMessage {
  id: string;
  /** Human label for where it lives: `# room`, a peer, or `↗ remote`. */
  place: string;
  sender: string;
  content: string;
  at: string | null;
  target: SearchTarget;
}

/** One message hit: the row plus the matched excerpt the panel renders. */
export interface MessageHit extends SearchableMessage {
  snippet: string;
}

/** One group room, normalized for search. */
export interface SearchableRoom {
  id: string;
  name: string;
  members: readonly string[];
}

/** A room hit is the room itself; the panel shows its name and its members. */
export type RoomHit = SearchableRoom;

/** The two groups the panel renders, each count the array's own length. */
export interface SearchHits {
  messages: MessageHit[];
  rooms: RoomHit[];
}

/** What the results panel is showing. `error` outranks `empty` on purpose. */
export type SearchState = "loading" | "error" | "empty" | "results";

const normalized = (text: string) => text.trim().toLowerCase();

/**
 * The excerpt of `text` around the first match of `query`.
 *
 * A hit is a pointer back into a conversation, not a second copy of it: the
 * whole message would push the other hits off screen, and the opening fragment
 * would drop the very words that matched. Whitespace is collapsed so a
 * multi-line message stays one readable row. When the query is not in the body
 * (the sender matched instead) the honest excerpt is the opening of the text.
 */
export function snippetAround(text: string, query: string, radius = 60): string {
  const clean = text.replace(/\s+/g, " ").trim();
  const q = normalized(query);
  if (clean.length <= radius * 2) return clean;
  const at = q ? clean.toLowerCase().indexOf(q) : -1;
  if (at < 0) return `${clean.slice(0, radius * 2)}…`;
  const start = Math.max(0, at - radius);
  const end = Math.min(clean.length, at + q.length + radius);
  return `${start > 0 ? "…" : ""}${clean.slice(start, end)}${
    end < clean.length ? "…" : ""
  }`;
}

/**
 * Group everything the workspace has loaded that matches `query`.
 *
 * A message matches on its body or its sender; a room matches on its name or
 * one of its members. An empty query is not a search - both groups are empty,
 * so a panel can never claim a match for "".
 *
 * Only loaded history is searchable: an unopened room has no messages in
 * memory, so the caller discloses how many rooms that leaves out rather than
 * letting this function's silence read as "nothing there".
 */
export function searchWorkspace(
  input: {
    messages: readonly SearchableMessage[];
    rooms: readonly SearchableRoom[];
  },
  query: string,
): SearchHits {
  const q = normalized(query);
  if (!q) return { messages: [], rooms: [] };
  return {
    messages: input.messages
      .filter((m) => `${m.content} ${m.sender}`.toLowerCase().includes(q))
      .map((m) => ({ ...m, snippet: snippetAround(m.content, q) })),
    rooms: input.rooms.filter((r) =>
      `${r.name} ${r.members.join(" ")}`.toLowerCase().includes(q),
    ),
  };
}

/**
 * Which state the panel renders.
 *
 * `error` is checked before `empty` when nothing was found: a read that failed
 * has not established that nothing matches, and rendering "No room or message
 * matches" over it would state a result the client never measured. When hits
 * DID come back the error is shown above them instead of replacing them, so a
 * partial source failure does not hide results that were read.
 */
export function searchState(input: {
  loading: boolean;
  error: string | null;
  messageCount: number;
  roomCount: number;
}): SearchState {
  if (input.loading) return "loading";
  const noHits = input.messageCount === 0 && input.roomCount === 0;
  if (input.error && noHits) return "error";
  if (noHits) return "empty";
  return "results";
}

/**
 * Does a Link inbox reason describe an unavailable feature rather than a
 * failed read?
 *
 * `listPhoenixLinkMessages` collapses both into `available: false` with the
 * server's sentence. A disabled or unconfigured Link answers 503 with a
 * remedy ("set [phoenix_link] ..."), which is a configuration state: on a
 * default install it is permanent, so treating it as a failure would put an
 * ErrorBox over every search and make the explicit no-match state
 * unreachable. Anything else is a real failure and stays an error.
 */
export function linkIsUnavailable(reason: string): boolean {
  const text = reason.toLowerCase();
  return (
    text.includes("phoenix link is disabled") ||
    text.includes("phoenix link has no private key") ||
    text.includes("phoenix_link.private_key could not be resolved")
  );
}

/**
 * The one search-failure sentence, or null when every source was searchable.
 *
 * Each source is attributed so the panel can say which read failed. Link is
 * folded in only when it is a real failure: a disabled/unconfigured Link is
 * reported by the caller as unavailable instead, because it is a feature
 * state, not a failed search.
 */
export function searchFailureReason(input: {
  roomsError: string | null;
  dmsError: string | null;
  linkError: string | null;
  error: string | null;
}): string | null {
  const linkFailure =
    input.linkError && !linkIsUnavailable(input.linkError)
      ? input.linkError
      : null;
  const reasons = [
    input.roomsError ? `Group rooms: ${input.roomsError}` : null,
    input.dmsError ? `A2A threads: ${input.dmsError}` : null,
    linkFailure ? `Phoenix Link: ${linkFailure}` : null,
    input.error ? `Workspace: ${input.error}` : null,
  ].filter((reason): reason is string => Boolean(reason));
  return reasons.length > 0 ? reasons.join(" · ") : null;
}

/** The shape of the conversation that is open, as far as a hit cares. */
export type OpenConversation =
  | { kind: "group"; name: string }
  | { kind: "dm"; peer: string }
  | { kind: "link"; remote: string };

/**
 * Does the open conversation hold the place this hit points at?
 *
 * Used to drop a jump request once the operator has navigated elsewhere, so a
 * stale target cannot scroll a room they are no longer looking at.
 */
export function targetIsOpen(
  target: SearchTarget,
  open: OpenConversation | null,
): boolean {
  if (!open) return false;
  if (target.kind === "group")
    return open.kind === "group" && open.name === target.name;
  if (target.kind === "dm")
    return open.kind === "dm" && open.peer === target.peer;
  return open.kind === "link" && open.remote === target.remote;
}
