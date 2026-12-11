// Roster vocabulary shared by the list rows, the room header and the details
// pane, so one member reads the same everywhere.

import type { MemberPresence, PresenceState } from "@/lib/comm";

/* ---------------- one presence vocabulary ---------------- */

/**
 * The resolved presence a surface renders.
 *
 * Five words and no more: the member is here and working (`online`/`busy`),
 * here but not working (`paused`), gone (`offline`), or nobody answered
 * (`unknown`). `unknown` is deliberately its own state, never `offline`: an
 * unanswered read is not an observation that the member is gone.
 */
export type PresenceKind = "online" | "busy" | "paused" | "offline" | "unknown";

/** One presence answer: the kind, its label, its dot and whether it works. */
export interface PresenceFact {
  kind: PresenceKind;
  /** The server's word, lowercased, or `null` when it reported none. */
  reported: string | null;
  /** The server's closed-vocabulary state, when its word is one of them. */
  state: PresenceState | null;
  /** A human label for the state. */
  label: string;
  /** The dot's semantic token class. */
  dotClass: string;
  /** True only when the member is here and working. */
  working: boolean;
}

interface PresenceRule {
  label: string;
  working: boolean;
}

const PRESENCE_RULES: Record<PresenceKind, PresenceRule> = {
  online: { label: "Online", working: true },
  busy: { label: "Busy", working: true },
  // `idle` is the roster's word for a member who is here but accepts no work;
  // the agent surfaces already paint that state with the paused token.
  paused: { label: "Paused", working: false },
  offline: { label: "Offline", working: false },
  unknown: { label: "Unknown", working: false },
};

/**
 * The one word-to-kind mapping.
 *
 * Matched whole against a fixed vocabulary - the earlier version chained
 * regexes over the raw status word, where `idle` appeared in the *first*
 * branch (drawing a green "working" dot for an idle agent) and `inactive`
 * matched `active` (drawing a green dot for a suspended one). A word outside
 * this list is `unknown`, never `offline`.
 */
function presenceKind(raw: string | null | undefined): PresenceKind {
  const state =
    typeof raw === "string" && raw.trim() ? raw.trim().toLowerCase() : "";
  if (state === "online") return "online";
  if (state === "busy") return "busy";
  if (state === "idle") return "paused";
  if (state === "paused") return "paused";
  if (state === "offline") return "offline";
  if (state === "unknown") return "unknown";
  return "unknown";
}

/** The dot for one kind; unknown is neutral, never the offline red. */
function dotClassFor(kind: PresenceKind): string {
  switch (kind) {
    case "online":
      return "bg-agent-status-online";
    case "busy":
      return "bg-agent-status-busy";
    case "paused":
      return "bg-agent-status-paused";
    case "offline":
      return "bg-destructive";
    default:
      return "bg-muted-foreground/40";
  }
}

/** The closed vocabulary a `PresenceState` word belongs to, when it is one. */
const PRESENCE_STATES: Readonly<Record<string, PresenceState>> = {
  online: "online",
  busy: "busy",
  idle: "idle",
  offline: "offline",
  unknown: "unknown",
};

/**
 * The one presence derivation.
 *
 * Accepts any status word a read may carry (the room roster's closed
 * `PresenceState`, the thread roster's free-form status, or nothing), and
 * answers with the five-word vocabulary above. An absent or unrecognised word
 * is `unknown` - never `offline`.
 */
export function resolvePresence(
  state: string | null | undefined,
): PresenceFact {
  const reported =
    typeof state === "string" && state.trim()
      ? state.trim().toLowerCase()
      : null;
  const kind = presenceKind(state);
  const rule = PRESENCE_RULES[kind];
  return {
    kind,
    reported,
    state: reported ? (PRESENCE_STATES[reported] ?? null) : null,
    label: rule.label,
    dotClass: dotClassFor(kind),
    working: rule.working,
  };
}

/**
 * The roster headline for a room header.
 *
 * Derived from the measured roster and stated in those terms: an unread roster
 * says the states are not read yet, never "nobody is working", and an all-idle
 * room says so.
 */
export function busySummary(entries: MemberPresence[]): string {
  if (entries.length === 0) return "presence not read yet";
  const facts = entries.map((entry) => resolvePresence(entry.state));
  const busy = facts.filter((fact) => fact.working).length;
  if (busy === 0) {
    const unknown = facts.filter((fact) => fact.kind === "unknown").length;
    if (unknown === facts.length) return "no member state reported";
    return "none working now";
  }
  return `${busy} of ${entries.length} working now`;
}

/**
 * The presence dot, from the server's resolved state.
 *
 * Kept as the surface's name for the one mapping in `resolvePresence`, so the
 * list rows and the roster panel cannot drift into two colour languages.
 */
export function presenceDotClass(state: PresenceState | null): string {
  return resolvePresence(state).dotClass;
}
