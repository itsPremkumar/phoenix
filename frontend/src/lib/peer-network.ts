// Typed client for the local-first Alpha peer network.
// The UI never invents peer state: every list, status, and delivery receipt is
// read from the Gateway, and failed requests reject with its detail.
import { get, send, asList, pick } from "./http";
// Local `record()` semantics were "a nested object, or {}" — the canonical
// `objectOr`. (api-envelope's own `record` returns null instead; not this.)
import { objectOr as record } from "./api-envelope";

export type PeerConversationMode =
  | "direct"
  | "one_to_many"
  | "many_to_one"
  | "many_to_many"
  | "broadcast"
  | "inbox";

export interface PeerNetworkStatus {
  enabled: boolean;
  identity: Record<string, unknown> & { agent_id?: string; name?: string };
  discovery: Record<string, unknown>;
  transports: Record<string, unknown>;
  persistence: Record<string, unknown>;
  pairing_code: string | null;
  limits: Record<string, number>;
}

export interface Peer {
  agent_id: string;
  name: string;
  description: string;
  version: string;
  url: string;
  websocket_url: string | null;
  preferred_transport: string;
  capabilities: string[];
  skills: unknown[];
  source: string;
  trust: string;
  first_seen: string;
  last_seen: string;
  paired_at: string | null;
  card: Record<string, unknown>;
}

export interface PeerDeliveryAttempt {
  status: string;
  transport: string | null;
  error: string | null;
  attempt_count: number | null;
  last_attempt_at: string | null;
  next_attempt_at: string | null;
}

/** The pairing row embedded in a peer detail (`phoenix_peer_pairing`). */
export interface PeerPairing {
  peer_id: string;
  state: string;
  scope: string;
  hide_from_ui: boolean;
  paired_at: string;
  revoked_at: string | null;
}

/** The trust ledger body (`peer_trust`): what a trust PATCH wrote. */
export interface PeerTrustState {
  peer_id: string;
  trust: string;
  note: string | null;
  updated_at: string | null;
}

/** The auto-reply ledger body (`peer_auto_reply`): what an auto-reply PATCH wrote. */
export interface PeerAutoReplyState {
  peer_id: string;
  enabled: boolean;
  updated_at: string | null;
}

/**
 * `GET /peer-network/peers/{id}` answers `{peer_id, pairing, trust, auto_reply}`:
 * a detail envelope, not a peer card. Identity fields (name, url, capabilities)
 * are not part of it, so they are absent here rather than invented blank.
 */
export interface PeerDetail {
  peer_id: string;
  pairing: PeerPairing | null;
  trust: PeerTrustState | null;
  auto_reply: PeerAutoReplyState | null;
}

/** How a peer arrived. Provenance only — it grants nothing, unlike `trust`. */
export type PeerLinkSource = "invite" | "manual-pair" | "remote-pair" | string;

/** What the paste-preview card shows before an operator confirms a connect. */
export interface InviteSummary {
  agent_id: string;
  name: string | null;
  url: string;
  websocket_url: string | null;
  expires_at: number | null;
  epoch: number | null;
  has_pairing_code: boolean;
}

export interface PeerInvite {
  invite: string;
  includes_pairing_code: boolean;
  single_use: boolean;
  epoch: number | null;
  expires_at: number | null;
  summary: InviteSummary;
  note: string;
}

export interface RedeemInviteResult {
  agent_id: string;
  name: string | null;
  url: string;
  epoch: number | null;
  note: string;
  peer: Peer | null;
}

export interface PeerConversation {
  conversation_id: string;
  mode: PeerConversationMode | string;
  title: string;
  status: string;
  participants: string[];
  metadata: Record<string, unknown>;
  created_at: string;
  updated_at: string;
}

export interface PeerDelivery {
  recipient_id: string;
  status: string;
  transport: string | null;
  error: string | null;
  delivered_at: string | null;
  read_at: string | null;
  /**
   * Absent on a Gateway that predates retry accounting. `null` therefore means
   * "this Gateway did not report it", which is a different fact from "0
   * attempts", and the UI must not render a dash for a retry that is genuinely
   * about to happen for the first time.
   */
  attempt_count?: number | null;
  last_attempt_at?: string | null;
  next_attempt_at?: string | null;
}

export interface PeerMessage {
  message_id: string;
  conversation_id: string;
  sender_id: string;
  recipients: string[];
  kind: string;
  text: string;
  payload: Record<string, unknown>;
  status: string;
  direction: string;
  created_at: string;
  delivered_at: string | null;
  read_at: string | null;
  delivery_error: string | null;
  deliveries: PeerDelivery[];
}

function str(record: Record<string, unknown>, key: string, fallback = ""): string {
  const value = record[key];
  return typeof value === "string" ? value : fallback;
}

function nullableStr(record: Record<string, unknown>, key: string): string | null {
  const value = record[key];
  return typeof value === "string" ? value : null;
}

function nullableRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/**
 * A pairing row, or null when the Gateway reported none. `state` is required:
 * a row without it is not a pairing and must not be shown as one.
 */
function toPairing(raw: Record<string, unknown> | null): PeerPairing | null {
  if (!raw) return null;
  const state = str(raw, "state");
  if (!state) return null;
  return {
    peer_id: str(raw, "peer_id"),
    state,
    scope: str(raw, "scope"),
    hide_from_ui: raw.hide_from_ui === true,
    paired_at: str(raw, "paired_at"),
    revoked_at: nullableStr(raw, "revoked_at"),
  };
}

/** A trust ledger body, or null when `trust` is absent (an unreadable record). */
function toTrustState(raw: Record<string, unknown> | null): PeerTrustState | null {
  if (!raw) return null;
  const trust = str(raw, "trust");
  if (!trust) return null;
  return {
    peer_id: str(raw, "peer_id"),
    trust,
    note: nullableStr(raw, "note"),
    updated_at: nullableStr(raw, "updated_at"),
  };
}

/** An auto-reply ledger body, or null when `enabled` is absent. */
function toAutoReplyState(raw: Record<string, unknown> | null): PeerAutoReplyState | null {
  if (!raw) return null;
  const enabled = raw.enabled;
  if (typeof enabled !== "boolean") return null;
  return {
    peer_id: str(raw, "peer_id"),
    enabled,
    updated_at: nullableStr(raw, "updated_at"),
  };
}

function toPeer(raw: Record<string, unknown>): Peer {
  return {
    agent_id: str(raw, "agent_id"),
    name: str(raw, "name"),
    description: str(raw, "description"),
    version: str(raw, "version", "unknown"),
    url: str(raw, "url"),
    websocket_url: nullableStr(raw, "websocket_url"),
    preferred_transport: str(raw, "preferred_transport", "unknown"),
    capabilities: asList(raw.capabilities, ["capabilities"]).map((item) => String(item)),
    skills: Array.isArray(raw.skills) ? raw.skills : [],
    source: str(raw, "source", "unknown"),
    trust: str(raw, "trust", "unknown"),
    first_seen: str(raw, "first_seen"),
    last_seen: str(raw, "last_seen"),
    paired_at: nullableStr(raw, "paired_at"),
    card: record(raw.card),
  };
}

function toConversation(raw: Record<string, unknown>): PeerConversation {
  return {
    conversation_id: str(raw, "conversation_id"),
    mode: str(raw, "mode", "unknown"),
    title: str(raw, "title", "Untitled peer conversation"),
    status: str(raw, "status", "unknown"),
    participants: asList(raw.participants, ["participants"]).map((item) => String(item)),
    metadata: record(raw.metadata),
    created_at: str(raw, "created_at"),
    updated_at: str(raw, "updated_at"),
  };
}

function numOrNull(record: Record<string, unknown>, key: string): number | null {
  const value = record[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function toDelivery(raw: Record<string, unknown>): PeerDelivery {
  return {
    recipient_id: str(raw, "recipient_id"),
    status: str(raw, "status", "unknown"),
    transport: nullableStr(raw, "transport"),
    error: nullableStr(raw, "error"),
    delivered_at: nullableStr(raw, "delivered_at"),
    read_at: nullableStr(raw, "read_at"),
    attempt_count: numOrNull(raw, "attempt_count"),
    last_attempt_at: nullableStr(raw, "last_attempt_at"),
    next_attempt_at: nullableStr(raw, "next_attempt_at"),
  };
}

function toMessage(raw: Record<string, unknown>): PeerMessage {
  return {
    message_id: str(raw, "message_id"),
    conversation_id: str(raw, "conversation_id"),
    sender_id: str(raw, "sender_id"),
    recipients: asList(raw.recipients, ["recipients"]).map((item) => String(item)),
    kind: str(raw, "kind", "message"),
    text: str(raw, "text"),
    payload: record(raw.payload),
    status: str(raw, "status", "unknown"),
    direction: str(raw, "direction", "unknown"),
    created_at: str(raw, "created_at"),
    delivered_at: nullableStr(raw, "delivered_at"),
    read_at: nullableStr(raw, "read_at"),
    delivery_error: nullableStr(raw, "delivery_error"),
    deliveries: asList(raw.deliveries, ["deliveries"]).map((item) => toDelivery(item as Record<string, unknown>)),
  };
}

function statusFrom(raw: Record<string, unknown>): PeerNetworkStatus {
  return {
    enabled: raw.enabled === true,
    identity: record(raw.identity),
    discovery: record(raw.discovery),
    transports: record(raw.transports),
    persistence: record(raw.persistence),
    pairing_code: nullableStr(raw, "pairing_code"),
    limits: Object.fromEntries(
      Object.entries(record(raw.limits)).flatMap(([key, value]) =>
        typeof value === "number" && Number.isFinite(value) ? [[key, value] as [string, number]] : [],
      ),
    ),
  };
}

export async function fetchPeerNetworkStatus(): Promise<PeerNetworkStatus> {
  return statusFrom(await get<Record<string, unknown>>("/peer-network/status"));
}

export async function listPeers(options: { skill?: string; trust?: string } = {}): Promise<Peer[]> {
  const query = new URLSearchParams();
  if (options.skill) query.set("skill", options.skill);
  if (options.trust) query.set("trust", options.trust);
  const suffix = query.toString() ? `?${query.toString()}` : "";
  const body = await get<Record<string, unknown>>(`/peer-network/peers${suffix}`);
  return asList(body, ["peers"]).map((raw) => toPeer(raw as Record<string, unknown>));
}

export async function discoverPeers(): Promise<Peer[]> {
  const body = await send<Record<string, unknown>>("/peer-network/discover", "POST", {});
  return asList(body, ["peers"]).map((raw) => toPeer(raw as Record<string, unknown>));
}

export async function publishPeerCardToGitHub(): Promise<void> {
  await send<Record<string, unknown>>("/peer-network/github/publish", "POST", {});
}

export async function pairPeer(body: { endpoint: string; pairing_code: string; expected_agent_id?: string | null }): Promise<Peer> {
  const response = await send<Record<string, unknown>>("/peer-network/pair", "POST", {
    endpoint: body.endpoint,
    pairing_code: body.pairing_code,
    expected_agent_id: body.expected_agent_id ?? null,
  });
  return toPeer(record(response.peer));
}

export async function rotatePairingCode(): Promise<string> {
  const response = await send<Record<string, unknown>>("/peer-network/pair/rotate", "POST", {});
  const code = pick(response, ["pairing_code"], null);
  if (typeof code !== "string" || !code) throw new Error("Gateway did not return a pairing code");
  return code;
}

export async function fetchPeer(agentId: string): Promise<PeerDetail> {
  const response = await get<Record<string, unknown>>(`/peer-network/peers/${encodeURIComponent(agentId)}`);
  return {
    peer_id: str(response, "peer_id"),
    pairing: toPairing(nullableRecord(response.pairing)),
    trust: toTrustState(nullableRecord(response.trust)),
    auto_reply: toAutoReplyState(nullableRecord(response.auto_reply)),
  };
}

export async function setPeerAutoReply(agentId: string, enabled: boolean): Promise<PeerAutoReplyState> {
  const response = await send<Record<string, unknown>>(`/peer-network/peers/${encodeURIComponent(agentId)}/auto-reply`, "PATCH", { enabled });
  // The route answers a ledger record `{id, collection, state, version, body, ...}`:
  // the policy lives in `body`, and there is no peer wrapper to read.
  const state = toAutoReplyState(nullableRecord(response.body));
  if (!state) throw new Error("Gateway did not return the auto-reply record for this peer");
  return state;
}

/**
 * Mint this installation's connection string.
 *
 * `includeSecret: false` returns the address-only form, which carries no pairing
 * code and is safe to post anywhere — the UI offers both and labels which one
 * was copied rather than leaving the operator to guess from the string.
 */
export async function buildInvite(options: { includeSecret?: boolean; ttlSeconds?: number } = {}): Promise<PeerInvite> {
  const query = new URLSearchParams();
  query.set("include_secret", String(options.includeSecret ?? true));
  if (options.ttlSeconds !== undefined) query.set("ttl_seconds", String(options.ttlSeconds));
  const body = await get<Record<string, unknown>>(`/peer-network/invite?${query.toString()}`);
  const summary = record(body.summary);
  return {
    invite: str(body, "invite"),
    includes_pairing_code: body.includes_pairing_code === true,
    single_use: body.single_use === true,
    epoch: typeof body.epoch === "number" && Number.isFinite(body.epoch) ? body.epoch : null,
    expires_at: typeof body.expires_at === "number" && Number.isFinite(body.expires_at) ? body.expires_at : null,
    summary: {
      agent_id: str(summary, "agent_id"),
      name: nullableStr(summary, "name"),
      url: str(summary, "url"),
      websocket_url: nullableStr(summary, "websocket_url"),
      expires_at: typeof summary.expires_at === "number" && Number.isFinite(summary.expires_at) ? summary.expires_at : null,
      epoch: typeof summary.epoch === "number" && Number.isFinite(summary.epoch) ? summary.epoch : null,
      has_pairing_code: summary.has_pairing_code === true,
    },
    note: str(body, "note"),
  };
}

export async function redeemInvite(invite: string, expectedAgentId?: string | null): Promise<RedeemInviteResult> {
  const body = await send<Record<string, unknown>>("/peer-network/invite/redeem", "POST", {
    invite,
    expected_agent_id: expectedAgentId ?? null,
  });
  const peer = record(body.peer);
  return {
    agent_id: str(body, "agent_id"),
    name: nullableStr(body, "name"),
    url: str(body, "url"),
    epoch: typeof body.epoch === "number" && Number.isFinite(body.epoch) ? body.epoch : null,
    note: str(body, "note"),
    peer: Object.keys(peer).length > 0 ? toPeer(peer) : null,
  };
}

export async function setPeerTrust(agentId: string, trust: "discovered" | "blocked"): Promise<PeerTrustState> {
  const response = await send<Record<string, unknown>>(`/peer-network/peers/${encodeURIComponent(agentId)}/trust`, "PATCH", { trust });
  // Same ledger-record envelope as auto-reply: the trust body is under `body`.
  const state = toTrustState(nullableRecord(response.body));
  if (!state) throw new Error("Gateway did not return the trust record for this peer");
  return state;
}

export async function listPeerConversations(): Promise<PeerConversation[]> {
  const body = await get<Record<string, unknown>>("/peer-network/conversations");
  return asList(body, ["conversations"]).map((raw) => toConversation(raw as Record<string, unknown>));
}

export async function createPeerConversation(body: {
  title: string;
  mode: PeerConversationMode;
  participants: string[];
  metadata?: Record<string, unknown>;
}): Promise<PeerConversation> {
  const response = await send<Record<string, unknown>>("/peer-network/conversations", "POST", {
    title: body.title,
    mode: body.mode,
    participants: body.participants,
    metadata: body.metadata ?? {},
  });
  return toConversation(response);
}

export async function listPeerMessages(conversationId: string, limit = 200): Promise<PeerMessage[]> {
  const bounded = Math.max(1, Math.min(limit, 1000));
  const body = await get<Record<string, unknown>>(`/peer-network/conversations/${encodeURIComponent(conversationId)}/messages?limit=${bounded}`);
  return asList(body, ["messages"]).map((raw) => toMessage(raw as Record<string, unknown>));
}

export async function sendPeerMessage(body: {
  conversation_id?: string | null;
  sender_id?: string | null;
  recipients?: string[];
  kind?: string;
  text: string;
  payload?: Record<string, unknown>;
  mode?: PeerConversationMode | null;
  title?: string | null;
  idempotency_key?: string | null;
}): Promise<PeerMessage> {
  const response = await send<Record<string, unknown>>("/peer-network/messages", "POST", {
    conversation_id: body.conversation_id ?? null,
    sender_id: body.sender_id ?? null,
    recipients: body.recipients ?? [],
    kind: body.kind ?? "chat",
    text: body.text,
    payload: body.payload ?? {},
    mode: body.mode ?? null,
    title: body.title ?? null,
    idempotency_key: body.idempotency_key ?? null,
  });
  return toMessage(response);
}

export async function markPeerMessageRead(messageId: string): Promise<PeerMessage> {
  const response = await send<Record<string, unknown>>(`/peer-network/messages/${encodeURIComponent(messageId)}/read`, "POST", {});
  return toMessage(record(response.message));
}
