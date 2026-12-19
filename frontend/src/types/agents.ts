/** Lifecycle state of an agent as reported by the roster. */
export type AgentStatus = "online" | "busy" | "attention" | "error" | "offline" | "paused";

/** Why an agent is asking for the user's attention. */
export type AttentionKind = "approval" | "input" | "failure" | "running" | "unread";

/**
 * One row of the agent roster.
 *
 * `statusReported` is deliberately separate from `status`: a roster can carry
 * a last-known status while the source is unreachable, and the UI must be able
 * to say "not reported" instead of presenting that stale value as live.
 * `unreadCount` is nullable for the same honesty reason - `null` means the
 * count is unknown and renders nothing, while `0` means known to be zero.
 */
export interface AgentRosterItem {
  name: string;
  displayName: string;
  title: string | null;
  description: string | null;
  avatar: string | null;
  status: AgentStatus;
  statusReported: boolean;
  machine: string | null;
  sectionId: string | null;
  hidden: boolean;
  pinned: boolean;
  isDefault: boolean;
  sortOrder: number;
  unreadCount: number | null;
  attentionKind: AttentionKind | null;
  lastActive: string | null;
}
