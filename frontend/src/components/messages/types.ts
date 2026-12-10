// Shared types for the Messages workspace.
//
// The section that owns the state lives in
// `components/sections/MessagesSection.tsx`; these declarations are the
// vocabulary its panels share, kept here so a panel module can name them
// without importing the section itself.

export type Filter =
  | "all"
  | "unread"
  | "groups"
  | "direct"
  | "a2u"
  | "decisions"
  | "blockers"
  | "external"
  // The inbox's attention family: approval, input or failure.
  | "needs-you";

/**
 * Which lens of the GROUPS section is on screen.
 *
 * `all` — the flat list of every group with its live bots — is the default
 * because "who is here, and what are they doing" is the question the list
 * answers; the nested `tree` and the live `working` lens are one click away.
 * Exactly one renders at a time, so a room is still listed once.
 */
export type GroupsTab = "all" | "tree" | "working";

export type Selection =
  | { kind: "group"; name: string }
  | { kind: "dm"; peer: string }
  // `peer` mirrors `remote` so the shared DM fallbacks (presence, mention
  // palette, header title) read the conversation counterpart the same way they
  // do for a local DM; `remote` is the address the composer sends to.
  | { kind: "link"; peer: string; remote: string };

/** One row of the conversation list: a group room, a DM or a link thread. */
export interface Conv {
  id: string;
  kind: "group" | "dm";
  title: string;
  subtitle: string;
  lastText: string;
  lastAt: string | null;
  /**
   * The measured unread count.
   *
   * Kept a number for the row's existing pill contract, paired with
   * `unreadReported`: when the count was never measured (an unread room
   * history) the pair reads as "not reported", and the attention model sees
   * `null` - never `0`, which would claim the room is read.
   */
  unread: number;
  /** `false` when no unread count was measured; absent means it was. */
  unreadReported?: boolean;
  /** The project this room is bound to (group tree), when known. */
  projectId?: string | null;
  /** The company that owns the project, when known. */
  companyId?: string | null;
  /** Lifecycle word from the room scope; `archived` files it in the archive. */
  scopeState?: string | null;
  members: string[];
  /** Phoenix Link remote conversations render as dm rows with this origin. */
  origin?: "local" | "phoenix-link";
  remoteName?: string;
}
