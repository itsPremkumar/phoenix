// Phoenix Link row helpers shared by the workspace and its transcript.
//
// A link conversation is keyed by counterparty, not by message: these three
// decide which row belongs to which conversation and how a row maps onto the
// transcript's ChatMsg shape.

import { OPERATOR, type ChatMsg } from "@/lib/comm";
import type { PhoenixLinkMessage } from "@/lib/phoenix-link";



/**
 * Map a Phoenix Link row onto the shared ChatMsg shape the transcript renders.
 * Outgoing rows were sent by the operator; incoming rows are untrusted data —
 * the detail pane's notice says so, the shape itself stays honest.
 */
export function linkToChatMsg(m: PhoenixLinkMessage): ChatMsg {
  return {
    id: `link:${m.id}`,
    sender: m.direction === "out" ? OPERATOR : m.from || "remote agent",
    content: m.text,
    at: m.at ? new Date(m.at * 1000).toISOString() : null,
    kind: "dm",
    read: m.read,
    to: m.direction === "out" ? m.to : OPERATOR,
  };
}

/** Does this link row belong to the given counterparty? Matches the resolved
 * hex key, the addressed form (npub/hex/handle), and the sender key — a
 * conversation opened by handle must still contain its own replies. */
export function linkBelongsTo(m: PhoenixLinkMessage, remote: string): boolean {
  return m.from === remote || m.to === remote || m.to_addressed === remote;
}

/** The counterparty a link row is conversed with: outgoing rows credit the
 * addressed form first (that is what the operator typed), incoming the sender. */
export function linkCounterparty(m: PhoenixLinkMessage): string {
  return (
    (m.direction === "out" ? m.to_addressed || m.to : m.from || m.to) || "remote agent"
  );
}
