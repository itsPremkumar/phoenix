// One identity for every surface that draws an agent or a room.
//
// The inbox row, the room header and the members rail each used to assemble a
// name, a picture and a tint from whichever read they happened to hold, so the
// same agent could wear a bot picture in one list, bare initials in another and
// a different colour in a third. This module is the one derivation: a caller
// passes the signals it has and renders the answer.

import { senderColor } from "@/lib/comm";
import { initials } from "./shared";

/**
 * The group accent token source: the one room tint.
 *
 * A room has no sender name to hash, so every room mark reads its colour from
 * this single value through `resolveIdentity`. Surfaces render
 * `identity.accent` rather than importing the raw colour, which keeps this the
 * only place the room palette is decided.
 */
export const GROUP_ACCENT = "#5566ff";

/** What a surface knows about an agent (or a room) when it asks. */
export interface IdentitySignals {
  /** The stable key: the bot name, or the room name with or without "# ". */
  name: string;
  /** A human label a roster reported, when one did. */
  displayName?: string | null | undefined;
  /** A profile picture or glyph, when one was read. */
  avatar?: string | null | undefined;
  /** True for a room, which is drawn as a group mark rather than a sender. */
  group?: boolean | undefined;
}

/** The one answer every surface renders. */
export interface AgentIdentity {
  /** The canonical key: a bot name, or a room name without its "# " prefix. */
  key: string;
  /** What the surface prints: the roster's display name, else the key. */
  displayName: string;
  /** The short address: `@name` for an agent, `#name` for a room. */
  handle: string;
  /** The two-character mark used when no picture was read. */
  initials: string;
  /** The picture or glyph, or `null` when none was read (initials render). */
  avatar: string | null;
  /** The one tint: the sender hash for an agent, the room tint for a room. */
  accent: string;
  /** True when this identity is a room. */
  group: boolean;
}

/**
 * Resolve every identity signal into one answer.
 *
 * The key is what the identity is stable by, so a room named "# atlas" and one
 * named "atlas" resolve to the same identity instead of two. A display name is
 * used only when one was reported; the picture is whatever was read, and an
 * absent one stays `null` so the mark falls back to initials rather than a
 * placeholder portrait.
 */
export function resolveIdentity(signals: IdentitySignals): AgentIdentity {
  const raw = signals.name.trim();
  const group = signals.group === true;
  const key = group ? raw.replace(/^#\s*/, "") : raw;
  const reported = signals.displayName?.trim() ?? "";
  const display = group ? reported.replace(/^#\s*/, "") : reported;
  const avatar = signals.avatar?.trim() || null;
  return {
    key,
    displayName: group ? `# ${display || key}` : display || key,
    handle: group ? `#${key}` : `@${key}`,
    initials: initials(key),
    avatar,
    accent: group ? GROUP_ACCENT : senderColor(key),
    group,
  };
}
