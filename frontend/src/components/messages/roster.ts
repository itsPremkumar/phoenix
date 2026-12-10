// Roster vocabulary shared by the list rows, the room header and the details
// pane, so one member reads the same everywhere.

import type { MemberPresence, PresenceState } from "@/lib/comm";

/**
 * The roster headline for a room header.
 *
 * Derived from the measured roster and stated in those terms: an unread roster
 * says the states are not read yet, never "nobody is working", and an all-idle
 * room says so.
 */
export function busySummary(entries: MemberPresence[]): string {
  if (entries.length === 0) return "presence not read yet";
  const busy = entries.filter(
    (e) => e.state === "busy" || e.state === "online",
  ).length;
  if (busy === 0) {
    const unknown = entries.filter(
      (e) => !e.state || e.state === "unknown",
    ).length;
    if (unknown === entries.length) return "no member state reported";
    return "none working now";
  }
  return `${busy} of ${entries.length} working now`;
}

/**
 * The presence dot, from the server's resolved state.
 *
 * Matched whole against a fixed set — the earlier version chained regexes
 * over the raw status word, where `idle` appeared in the *first* branch
 * (drawing a green "working" dot for an idle agent) and `inactive` matched
 * `active` (drawing a green dot for a suspended one). The server now resolves
 * a closed vocabulary, so there is nothing left to pattern-match: an absent
 * state is a neutral dot and never an online one. The list rows and the
 * roster panel share this one mapping so a bot is the same colour in both.
 */
export function presenceDotClass(state: PresenceState | null): string {
  if (state === "online") return "bg-agent-status-online";
  if (state === "busy") return "bg-agent-status-busy";
  if (state === "idle") return "bg-muted-foreground";
  if (state === "offline") return "bg-destructive";
  return "bg-muted-foreground/40";
}
