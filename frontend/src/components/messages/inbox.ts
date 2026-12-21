// The inbox's organizing rules: scope, filter, attention and section order.
//
// Everything here is pure and dependency-free apart from the A→U recipient
// rule it reuses from `@/lib/messages-view` (never a second copy of it), so the
// same functions decide what a chip shows, which section a row lands in and
// which attention kind a row carries. The JSX in `ConversationList` only
// renders the answers.
//
// The vocabulary is the workspace's own:
//
// - **A2A** is the chip's name for the whole direct mailbox - agent↔agent and
//   agent→you alike. The folded **Agent-only threads** section is the strict
//   subset that PROVES you are not a participant; it never borrows the word.
// - **A→U** is the same mailbox narrowed to mail an agent addressed to you.
// - **Attention** is one priority list: approval > input > failure > running >
//   unread. A row reports the first kind it can prove, and an unread count the
//   server did not report is `null` - never `0`, which would claim "read".

import { isInboundToUser, unreadLabel } from "@/lib/messages-view";
import type { Filter } from "./types";

/* ---------------- the two chip rows ---------------- */

/** The six scopes of the inbox; exactly one is active. */
export type InboxScope =
  | "all"
  | "groups"
  | "direct"
  | "projects"
  | "companies"
  | "archived";

/** The five filters of the inbox; exactly one is active. */
export type InboxFilter = "needs-you" | "unread" | "a2a" | "a2u" | "all";

export const SCOPE_LABELS: Record<InboxScope, string> = {
  all: "All",
  groups: "Groups",
  // The whole direct mailbox, agent↔agent and agent→you alike. A2A is the
  // workspace's own name for it, so the scope chip and the focus vocabulary
  // do not spell the same mailbox two different ways.
  direct: "A2A",
  projects: "Projects",
  companies: "Companies",
  archived: "Archived",
};

/**
 * The focus vocabulary -> copy, one place.
 *
 * `direct` is labelled **A2A** and `a2u` **A→U**: the pair names the two
 * directions of the same mailbox. The keys stay the wire/state words.
 */
export const FILTER_LABELS: Record<Filter, string> = {
  all: "All",
  unread: "Unread",
  groups: "Groups",
  direct: "A2A",
  a2u: "A→U",
  decisions: "Decisions",
  blockers: "Blockers",
  "needs-you": "Needs you",
};

/* ---------------- one chip registry ---------------- */

/**
 * One chip of the inbox's single filter line.
 *
 * `shared` marks the one **All**: it is rendered once and resets both facets,
 * where the old two-row bar carried an All in each row. A scope chip and a
 * focus chip are independent selections (at most one of each), so the line
 * still expresses every combination the two rows did.
 */
export type InboxChip =
  | { id: InboxScope; facet: "scope"; shared?: boolean }
  | { id: Filter; facet: "focus" };

/**
 * Every chip, in reading order.
 *
 * This is the only hand-written chip list: the filter bar renders it, the
 * counts are keyed by it, and `INBOX_SCOPES` derives from it. A chip added
 * here appears in all three, so a chip cannot exist in the UI but be missing
 * from the counts (or the reverse).
 */
export const INBOX_CHIPS: readonly InboxChip[] = [
  { id: "all", facet: "scope", shared: true },
  { id: "groups", facet: "scope" },
  { id: "direct", facet: "scope" },
  { id: "projects", facet: "scope" },
  { id: "companies", facet: "scope" },
  { id: "archived", facet: "scope" },
  { id: "needs-you", facet: "focus" },
  { id: "unread", facet: "focus" },
  { id: "a2u", facet: "focus" },
  { id: "decisions", facet: "focus" },
  { id: "blockers", facet: "focus" },
];

/** The scope chips, in registry order (the six scopes, exactly one active). */
export const INBOX_SCOPES: readonly InboxScope[] = INBOX_CHIPS.flatMap((chip) =>
  chip.facet === "scope" ? [chip.id] : [],
);

/** The chip's operator-facing copy, from the one label table per facet. */
export function chipLabel(chip: InboxChip): string {
  return chip.facet === "scope" ? SCOPE_LABELS[chip.id] : FILTER_LABELS[chip.id];
}

/**
 * The `matchesInboxFilter` vocabulary, in reading order.
 *
 * This is the predicate's value list, not the chip row: A2A is the `direct`
 * scope on the row now, so the row is `INBOX_CHIPS`. The five values stay the
 * type's own enumeration for the pure matching tests.
 */
export const INBOX_FILTERS: readonly InboxFilter[] = [
  "needs-you",
  "unread",
  "a2a",
  "a2u",
  "all",
];

/* ---------------- one attention model ---------------- */

/** Why a conversation is asking for the reader's attention, most urgent first. */
export type AttentionKind =
  | "approval"
  | "input"
  | "failure"
  | "running"
  | "unread";

export const ATTENTION_ORDER: readonly AttentionKind[] = [
  "approval",
  "input",
  "failure",
  "running",
  "unread",
];

export const ATTENTION_LABELS: Record<AttentionKind, string> = {
  approval: "Approval waiting",
  input: "Input needed",
  failure: "Failure reported",
  running: "Running now",
  unread: "Unread",
};

/**
 * The message kinds that ask for each attention family.
 *
 * These are the workspace's existing envelope vocabulary (`MESSAGE_KINDS` /
 * `DM_MESSAGE_KINDS`) - the same words the composer offers and the transcript
 * renders. A kind this build does not know asks for nothing.
 */
const APPROVAL_KINDS: readonly string[] = [
  "approval_request",
  "approval",
  "review",
  "task_request",
];
const INPUT_KINDS: readonly string[] = ["question", "request", "handoff"];
const FAILURE_KINDS: readonly string[] = [
  "blocker",
  "warning",
  "escalation",
  "incident",
  "error",
  "failure",
];
/** A stopped agent that awaits a decision is the input family. */
const INPUT_ACTIVITY: readonly string[] = ["blocked"];
const FAILURE_ACTIVITY: readonly string[] = ["crashed", "unresponsive"];
const RUNNING_ACTIVITY: readonly string[] = ["working"];
/**
 * Presence words that mean a member is here and working, not merely enrolled.
 *
 * This module may only depend on `@/lib/messages-view` (its suite enforces
 * that), so the working predicate is stated here in the same two words the
 * roster's presence resolver treats as working. A rendered dot reads
 * `resolvePresence`; this list only decides whether to raise the running
 * attention kind.
 */
const RUNNING_PRESENCE: readonly string[] = ["busy", "online"];

/** One message as the attention model reads it. */
interface InboxMessage {
  kind: string;
  sender: string;
  to?: string | null | undefined;
  read?: boolean | undefined;
  deleted?: boolean | undefined;
}

/**
 * One conversation as the organizer sees it.
 *
 * `unread` is the measured count or `null` when it was not reported: the row,
 * the section and the attention model all keep that distinction.
 */
export interface InboxItem {
  id: string;
  kind: "group" | "dm";
  /** Every message the workspace has loaded for this conversation. */
  messages: readonly InboxMessage[];
  unread: number | null;
  /** The project this room is bound to, from the group tree. */
  projectId?: string | null;
  /** The company that owns the project, when known. */
  companyId?: string | null;
  /** Lifecycle word from the room scope; `archived` files it in the archive. */
  scopeState?: string | null;
  /** Measured agent activity words, or `null` when the read did not answer. */
  activity?: readonly string[] | null;
  /** Measured member presence states, or `null` when the roster was not read. */
  presence?: readonly (string | null)[] | null;
}

/* ---------------- one unread fact ---------------- */

/**
 * One unread count as every surface should read it.
 *
 * `count` is the measured number or `null` when it was not reported. `null` is
 * not `0`: 0 says the conversation was read, `null` says nobody measured it,
 * and the two must never collapse into one another.
 */
export interface UnreadFact {
  /** The measured count, or `null` when it was not reported. */
  count: number | null;
  /** True only for a measured positive count. */
  hasUnread: boolean;
  /** The attention kind the count contributes, if any. */
  attention: AttentionKind | null;
  /** That kind's one label, from `ATTENTION_LABELS`. */
  attentionLabel: string | null;
  /** The pill's text: `null` for a measured zero, `–` for unreported, else the capped count. */
  pillLabel: string | null;
  /** A full sentence for a title or an accessible name. */
  label: string;
}

/**
 * The one unread derivation.
 *
 * `reported: false` is the `Conv.unreadReported` pair: the row carries a number
 * but the read never measured it, so it is treated exactly like `null`. A
 * negative count (which no server should send) is clamped rather than rendered.
 */
export function resolveUnread(input: {
  count: number | null | undefined;
  /** `false` when the conversation never measured its count. */
  reported?: boolean;
}): UnreadFact {
  const measured =
    input.reported === false ||
    input.count === null ||
    input.count === undefined
      ? null
      : Math.max(0, Math.floor(input.count));
  if (measured === null) {
    return {
      count: null,
      hasUnread: false,
      attention: null,
      attentionLabel: null,
      pillLabel: "–",
      label: "Unread count not reported",
    };
  }
  if (measured === 0) {
    return {
      count: 0,
      hasUnread: false,
      attention: null,
      attentionLabel: null,
      pillLabel: null,
      label: "No unread messages",
    };
  }
  return {
    count: measured,
    hasUnread: true,
    attention: "unread",
    attentionLabel: ATTENTION_LABELS.unread,
    pillLabel: unreadLabel(measured),
    label: `${measured} unread message${measured === 1 ? "" : "s"}`,
  };
}

function lastLive(messages: readonly InboxMessage[]): InboxMessage | null {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message && !message.deleted) return message;
  }
  return null;
}

/**
 * Was this message addressed to the operator?
 *
 * A room message carries no single recipient, so for a group an absent `to`
 * means the room. In a direct thread an absent `to` is an unreported
 * recipient, which is not evidence that it was you - the same rule
 * `isInboundToUser` applies to A→U.
 */
function addressedToMe(
  item: InboxItem,
  message: InboxMessage,
  me: string,
): boolean {
  if (!me || message.sender === me) return false;
  if (message.to) return message.to === me;
  return item.kind === "group";
}

/**
 * The one attention derivation.
 *
 * It collects every provable signal from the existing reads - the last live
 * message, measured room activity, measured presence and the unread count -
 * and returns the highest-priority kind. `null` means nothing could be proved,
 * which is not the same as "all quiet": a roster nobody read contributes no
 * running claim, and an unread count nobody reported contributes no unread one.
 */
export function attentionOf(item: InboxItem, me: string): AttentionKind | null {
  const signals = new Set<AttentionKind>();
  const last = lastLive(item.messages);
  if (last && addressedToMe(item, last, me)) {
    if (APPROVAL_KINDS.includes(last.kind)) signals.add("approval");
    if (INPUT_KINDS.includes(last.kind)) signals.add("input");
    if (FAILURE_KINDS.includes(last.kind)) signals.add("failure");
  }
  for (const activity of item.activity ?? []) {
    if (INPUT_ACTIVITY.includes(activity)) signals.add("input");
    if (FAILURE_ACTIVITY.includes(activity)) signals.add("failure");
    if (RUNNING_ACTIVITY.includes(activity)) signals.add("running");
  }
  for (const state of item.presence ?? []) {
    if (state !== null && RUNNING_PRESENCE.includes(state)) signals.add("running");
  }
  // A count the server did not report is null: it is neither "0 unread" nor
  // evidence of unread, so it can only stay out of the claim.
  const unread = resolveUnread({ count: item.unread });
  if (unread.attention) signals.add(unread.attention);
  return ATTENTION_ORDER.find((kind) => signals.has(kind)) ?? null;
}

/** Sort position for an attention kind; unclassified rows come last. */
export function attentionRank(kind: AttentionKind | null): number {
  if (kind === null) return ATTENTION_ORDER.length;
  const index = ATTENTION_ORDER.indexOf(kind);
  return index === -1 ? ATTENTION_ORDER.length : index;
}

/* ---------------- scope and filter predicates ---------------- */

/**
 * Does a conversation belong to a scope?
 *
 * Each scope is one of the lists the workspace already has - rooms, direct
 * threads, rooms bound to a project, and that project's company - so nothing
 * is duplicated to make a scope. A company-owned room is filed under Companies
 * and a plain project room under Projects: the company binding is the more
 * specific scope, so the two lists never show the same room under one chip
 * press. Archived rooms live in the archive: they are reachable there and are
 * not counted again under All.
 */
export function matchesScope(item: InboxItem, scope: InboxScope): boolean {
  const archived = item.scopeState === "archived";
  if (scope === "archived") return archived;
  if (archived) return false;
  switch (scope) {
    case "all":
      return true;
    case "groups":
      return item.kind === "group";
    case "direct":
      return item.kind === "dm";
    case "projects":
      return item.kind === "group" && Boolean(item.projectId) && !item.companyId;
    case "companies":
      return item.kind === "group" && Boolean(item.companyId);
  }
}

/**
 * Does a conversation pass a filter?
 *
 * `a2a` is the whole direct mailbox and `a2u` its operator-addressed slice;
 * `unread` requires a measured positive count; `needs-you` is the attention
 * family that asks for a decision, an answer or a failure read.
 */
export function matchesInboxFilter(
  item: InboxItem,
  filter: InboxFilter,
  me: string,
): boolean {
  switch (filter) {
    case "all":
      return true;
    case "needs-you": {
      const kind = attentionOf(item, me);
      return kind === "approval" || kind === "input" || kind === "failure";
    }
    case "unread":
      return resolveUnread({ count: item.unread }).hasUnread;
    case "a2a":
      return item.kind === "dm";
    case "a2u":
      // A→U is the local mailbox's recipient field, exactly as the workspace
      // already reads it; the shared rule owns the direction test and this
      // is only the shape adaptation from the inbox row to its two fields.
      return (
        item.kind === "dm" &&
        isInboundToUser(
          item.messages.map((m) => ({ sender: m.sender, to: m.to ?? null })),
          me,
        )
      );
  }
}

/* ---------------- sections ---------------- */

export type InboxSectionKey =
  | "needs-you"
  | "unread"
  | "direct"
  | "agent-conversations"
  | "group-rooms"
  | "projects"
  | "companies";

/** The display order: attention first, then the structural lists. */
const INBOX_SECTION_ORDER: readonly InboxSectionKey[] = [
  "needs-you",
  "unread",
  "direct",
  "agent-conversations",
  "group-rooms",
  "projects",
  "companies",
];

const SECTION_LABELS: Record<InboxSectionKey, string> = {
  "needs-you": "Needs you",
  unread: "Unread",
  direct: "Direct",
  "agent-conversations": "Agent-only threads",
  "group-rooms": "Group rooms",
  projects: "Projects",
  companies: "Companies",
};

export interface InboxSection<T extends InboxItem = InboxItem> {
  key: InboxSectionKey;
  label: string;
  rows: T[];
  /**
   * True for the agent-only slice: it starts folded and is opened by its
   * disclosure.
   */
  collapsible: boolean;
  defaultOpen: boolean;
}

/**
 * A direct thread that PROVES it never involves the operator is an
 * agent↔agent conversation.
 *
 * The proof is the header's (`directFlow` in `room-header.ts`): a known sender
 * other than you AND a reported recipient other than you. An unreported or
 * empty recipient is the absence of an answer, not evidence of agent-only mail
 * - such a thread stays Direct, where the operator can open it and find out.
 * A thread with no loaded messages is not claimed either.
 */
function isAgentOnly(item: InboxItem, me: string): boolean {
  if (item.kind !== "dm") return false;
  if (item.messages.length === 0) return false;
  return item.messages.every(
    (message) =>
      message.sender !== me &&
      typeof message.to === "string" &&
      message.to.length > 0 &&
      message.to !== me,
  );
}

/**
 * File every row into exactly one section.
 *
 * First match wins, so a conversation is listed once: the attention trays
 * first, then the direct family (operator-involving threads under Direct, the
 * proven agent-only slice under its folded section), then rooms by their
 * company and project binding. A company-owned room is filed under Companies
 * and a plain project room under Projects, so both sections are reachable and
 * agree with their scope chips. Every section is returned with its own rows;
 * callers drop the empty ones with `orderedSections`.
 */
export function inboxSections<T extends InboxItem>(
  items: readonly T[],
  me: string,
): InboxSection<T>[] {
  const buckets: Record<InboxSectionKey, T[]> = {
    "needs-you": [],
    unread: [],
    direct: [],
    "agent-conversations": [],
    "group-rooms": [],
    projects: [],
    companies: [],
  };
  for (const item of items) {
    const attention = attentionOf(item, me);
    if (
      attention === "approval" ||
      attention === "input" ||
      attention === "failure"
    ) {
      buckets["needs-you"].push(item);
    } else if (attention === "unread") {
      buckets.unread.push(item);
    } else if (item.kind === "dm") {
      if (isAgentOnly(item, me)) buckets["agent-conversations"].push(item);
      else buckets.direct.push(item);
    } else if (item.companyId) {
      buckets.companies.push(item);
    } else if (item.projectId) {
      buckets.projects.push(item);
    } else {
      buckets["group-rooms"].push(item);
    }
  }
  return INBOX_SECTION_ORDER.map((key) => ({
    key,
    label: SECTION_LABELS[key],
    rows: buckets[key],
    collapsible: key === "agent-conversations",
    defaultOpen: key !== "agent-conversations",
  }));
}

/** Only the non-empty sections, in display order. */
export function orderedSections<T extends InboxItem>(
  sections: readonly InboxSection<T>[],
): InboxSection<T>[] {
  return sections
    .filter((section) => section.rows.length > 0)
    .sort(
      (a, b) =>
        INBOX_SECTION_ORDER.indexOf(a.key) - INBOX_SECTION_ORDER.indexOf(b.key),
    );
}

/**
 * The inbox with its group rows removed, for when a GROUPS lens is open.
 *
 * The lens (tree / working now) re-lists the groups, so keeping the group
 * rows in the sections below it would list a room twice. Only group rows are
 * removed: a Direct thread, the folded agent-only slice and the attention
 * trays that hold DM rows stay reachable beside the lens instead of vanishing
 * with it.
 */
export function withoutGroupRows<T extends InboxItem>(
  sections: readonly InboxSection<T>[],
): InboxSection<T>[] {
  return sections.map((section) => ({
    ...section,
    rows: section.rows.filter((row) => row.kind !== "group"),
  }));
}

/** Is a section open? The agent-only slice's own default is folded. */
export function sectionIsOpen(
  section: InboxSection,
  toggled: Readonly<Record<string, boolean>>,
): boolean {
  return toggled[section.key] ?? section.defaultOpen;
}

export function sectionHeadingId(key: InboxSectionKey): string {
  return `messages-inbox-${key}-heading`;
}

export function sectionBodyId(key: InboxSectionKey): string {
  return `messages-inbox-${key}-rows`;
}

/* ---------------- empty states ---------------- */

export interface InboxEmptyState {
  title: string;
  hint: string;
  actionLabel: string;
  nextScope: InboxScope;
  nextFilter: Filter;
}

/**
 * What an empty list says under the active chips.
 *
 * It names the scope and filter that produced the emptiness and offers the
 * next move - never "No chats yet", which is a claim about the inbox, not
 * about the lens. The filter is the active `Filter` itself: the old
 * `InboxFilter` bridge existed only to translate between two spellings of the
 * same values.
 */
export function inboxEmptyState(
  scope: InboxScope,
  filter: Filter,
): InboxEmptyState {
  const scopeLabel = SCOPE_LABELS[scope];
  switch (filter) {
    case "needs-you":
      return {
        title: `Nothing needs you in ${scopeLabel}.`,
        hint: "No conversation here is waiting on a decision, an answer or a failure read.",
        actionLabel: "Show all",
        nextScope: scope,
        nextFilter: "all",
      };
    case "unread":
      return {
        title: `No unread conversations in ${scopeLabel}.`,
        hint: "Only a measured count counts as unread; an unreported one is not shown as zero.",
        actionLabel: "Show all",
        nextScope: scope,
        nextFilter: "all",
      };
    case "direct":
      return {
        title: `No direct threads in ${scopeLabel}.`,
        hint: "A2A is every direct thread - agent to agent and agent to you alike.",
        actionLabel: "Show all",
        nextScope: scope,
        nextFilter: "all",
      };
    case "a2u":
      return {
        title: `No agent mail addressed to you in ${scopeLabel}.`,
        hint: "A→U counts only mail an agent addressed to you by name; a message with no reported recipient is not counted.",
        actionLabel: "Show all direct threads",
        nextScope: scope,
        nextFilter: "direct",
      };
    case "all":
      if (scope === "all") {
        return {
          title: "No conversations in All.",
          hint: "Everything in this inbox is archived; the archive keeps it.",
          actionLabel: "Open the archive",
          nextScope: "archived",
          nextFilter: "all",
        };
      }
      return {
        title: `No conversations in ${scopeLabel}.`,
        hint: "This scope is empty right now; the other scopes are unaffected.",
        actionLabel: "Show all scopes",
        nextScope: "all",
        nextFilter: "all",
      };
    default:
      // groups / decisions / blockers: a real lens with no rows under it.
      return {
        title: `No conversations match ${FILTER_LABELS[filter]} in ${scopeLabel}.`,
        hint: "This lens is empty right now; the other chips are unaffected.",
        actionLabel: "Show all",
        nextScope: scope,
        nextFilter: "all",
      };
  }
}
