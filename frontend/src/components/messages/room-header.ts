// The room header contract: one answer for every conversation kind.
//
// The header is the same component for a group room, a direct thread and an
// external conversation, so the words it shows are derived here instead of
// being spelled out per branch in JSX. The vocabulary is the workspace's own:
//
// - **A2A** is the workspace's name for the whole direct mailbox, but this
//   header claims it only for a thread that PROVES you are not a participant
//   (an agent↔agent thread you observe). The inbox files that same proof under
//   its folded "Agent-only threads" section, never under the A2A chip.
// - **A→U** is the same mailbox narrowed to mail an agent addressed to you.
// - A direct thread you wrote in is still `direct` - a reply, not an audience.
//
// The module is dependency-light on purpose: `messages-view` owns the A→U
// direction rule, and the test transpiles this file with a `require` that
// refuses anything else.

import { isInboundToUser, type DirectedMessage } from "@/lib/messages-view";

/** The conversation shapes the workspace selects. */
export type HeaderConversationKind = "group" | "dm" | "link";

/** The direction of a direct thread, as the header and composer read it. */
export type DirectFlow = "a2a" | "a2u" | "direct";

/** Whether the reader can speak here or is only watching. */
export type HeaderMode = "reply" | "observe";

/** A project or company the open room is bound to. */
export interface HeaderContextChip {
  kind: "project" | "company";
  id: string;
  name: string;
}

/** Everything the contract needs, all of it already read by the workspace. */
export interface RoomHeaderInput {
  kind: HeaderConversationKind;
  /** The group's name; absent for direct and external threads. */
  name?: string | undefined;
  /** The direct counterpart, or the remote agent of a Link thread. */
  peer?: string | undefined;
  /** The open conversation's loaded messages, for the direct direction. */
  messages?: readonly DirectedMessage[] | undefined;
  /** The operator's own name. */
  me: string;
  /** How many members the room reports. */
  memberCount?: number | undefined;
  /** The roster headline (`membershipHeadline`), when a roster was read. */
  rosterLine?: string | undefined;
  /** The presence line (`busySummary`), when presence was read. */
  presenceLine?: string | undefined;
  project?: { id: string; name: string } | null | undefined;
  company?: { id: string; name: string } | null | undefined;
}

/** The header's single contract: identity, badge, meta line and voice. */
export interface RoomHeaderContract {
  kind: "group" | "a2u" | "a2a" | "direct" | "external";
  title: string;
  badge: string;
  meta: string;
  mode: HeaderMode;
  /** True only when the reader is observing an agent↔agent thread. */
  observeOnly: boolean;
  chips: HeaderContextChip[];
}

/**
 * The direction of a direct thread.
 *
 * `a2a` is claimed only when every message PROVES the operator is not a
 * participant: a known sender other than you and a reported recipient other
 * than you. An unreported recipient is not evidence of agent-only mail - it is
 * the absence of an answer - so such a thread falls through to `a2u`/`direct`
 * rather than telling you to observe a room you may be in.
 */
export function directFlow(
  messages: readonly DirectedMessage[],
  me: string,
): DirectFlow {
  if (!me) return "direct";
  const provesAgentOnly =
    messages.length > 0 &&
    messages.every(
      (message) =>
        message.sender !== me &&
        typeof message.to === "string" &&
        message.to.length > 0 &&
        message.to !== me,
    );
  if (provesAgentOnly) return "a2a";
  if (isInboundToUser(messages, me)) return "a2u";
  return "direct";
}

/** The named agents a direct thread involves, in first-appearance order. */
export function directParticipants(
  messages: readonly DirectedMessage[],
  me: string,
): string[] {
  const names: string[] = [];
  const add = (name: string | null | undefined) => {
    if (!name || name === me || name === "?" || name === "all") return;
    if (!names.includes(name)) names.push(name);
  };
  for (const message of messages) {
    add(message.sender);
    add(message.to);
  }
  return names;
}

/** `a ↔ b` when both sides are known, else the best name we have. */
function a2aTitle(peer: string | undefined, participants: string[]): string {
  const [first, second] = participants;
  if (first && second) return `${first} ↔ ${second}`;
  if (first && peer && peer !== first) return `${first} ↔ ${peer}`;
  return first ?? peer ?? "direct thread";
}

/** The meta line of a direct thread: a direction word or the agent count. */
function directMeta(flow: DirectFlow, participants: string[]): string {
  if (flow !== "a2a") return "direct";
  const agents = Math.max(participants.length, 2);
  return `${agents} agents`;
}

/**
 * One header contract for the open conversation.
 *
 * A group states its name, member count and bound project/company. A direct
 * thread states its direction: A→U mail, an A2A room you observe, or a reply.
 * The external transport keeps its own identity and is never dressed as A2A.
 */
export function roomHeaderContract(input: RoomHeaderInput): RoomHeaderContract {
  const chips: HeaderContextChip[] = [];
  if (input.project) {
    chips.push({
      kind: "project",
      id: input.project.id,
      name: input.project.name,
    });
  }
  if (input.company) {
    chips.push({
      kind: "company",
      id: input.company.id,
      name: input.company.name,
    });
  }

  if (input.kind === "group") {
    const count = input.memberCount ?? 0;
    const countLine = `${count} ${count === 1 ? "member" : "members"}`;
    const meta = [countLine];
    if (input.rosterLine && input.rosterLine !== countLine) {
      meta.push(input.rosterLine);
    }
    if (input.presenceLine) meta.push(input.presenceLine);
    return {
      kind: "group",
      title: `# ${input.name ?? "group"}`,
      badge: "group",
      meta: meta.join(" · "),
      mode: "reply",
      observeOnly: false,
      chips,
    };
  }

  if (input.kind === "link") {
    return {
      kind: "external",
      title: input.peer ?? "external agent",
      badge: "external",
      meta: "Phoenix Link · end-to-end encrypted",
      mode: "reply",
      observeOnly: false,
      chips,
    };
  }

  const messages = input.messages ?? [];
  const flow = directFlow(messages, input.me);
  const participants = directParticipants(messages, input.me);
  const title = input.peer ?? "direct thread";
  if (flow === "a2a") {
    return {
      kind: "a2a",
      title: a2aTitle(input.peer, participants),
      badge: "A2A",
      meta: directMeta(flow, participants),
      mode: "observe",
      observeOnly: true,
      chips,
    };
  }
  return {
    kind: flow === "a2u" ? "a2u" : "direct",
    title,
    badge: flow === "a2u" ? "A→U" : "direct",
    meta: directMeta(flow, participants),
    mode: "reply",
    observeOnly: false,
    chips,
  };
}
