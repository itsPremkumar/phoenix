import { get, send, asList, pick } from "./http";
import { subscribeSseChannel, type SseChannelStatus } from "./sse-channel";

/**
 * The same-origin API prefix the SSE streams open against.
 *
 * Deliberately a literal, not an `api-client` import: the unit suites compile
 * this module against an `./http` stub, and the runtime base is the origin
 * that serves the app (Vite proxy in dev, the Gateway in production).
 */
const ROOM_SSE_BASE = "/api";
import { fetchRoster, fetchInbox, registerRosterAgent } from "./inbox";
import type { Breadcrumb, MembershipRule, RoomRoster, RoomScope, RoomState, RulePreview, TreeNode } from "./groups-tree";
import { toRoomActivity, type RoomActivity } from "./group-activity";

export type { Breadcrumb, MembershipRule, RoomRoster, RoomScope, RoomState, RulePreview, TreeNode };
export type { RoomActivity } from "./group-activity";

export const OPERATOR = "operator";

/** Sender colors, WhatsApp-style (stable per name). */
const SENDER_COLORS = [
  "#35cd71", "#00a0f4", "#e542a3", "#ff8c00", "#7c5cff",
  "#00b8a9", "#e5c100", "#ef4b4b", "#4b9bef", "#9b59b6",
] as const;

export function senderColor(name: string): string {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) >>> 0;
  return SENDER_COLORS[h % SENDER_COLORS.length] ?? SENDER_COLORS[0];
}

export interface ChatMsg {
  id: string;
  sender: string;
  content: string;
  /** Server stamp, or `null` when the row carried none — never `""` as a time. */
  at: string | null;
  kind: string;
  read?: boolean | undefined;
  /**
   * The *named* recipient on a direct row, from the mailbox's own
   * `receiver_name`.
   *
   * Optional because only mailboxes carry it: a room message is addressed to
   * the room, and an older Gateway may omit the field. Absent therefore means
   * "no reported recipient" — the A→U lens treats that as *not* addressed to
   * you (see `isInboundToUser`) rather than guessing from the sender.
   */
  to?: string | null;
  /** Id of the message this replies to, or `null` when it is not a reply. */
  replyTo?: string | null;
  /** `{room, sender}` when this message was forwarded here, else `null`. */
  forwardedFrom?: { room: string; sender: string } | null;
  /** Set once the body was edited in place. */
  editedAt?: string | null;
  /** A deleted row keeps its id so replies still resolve. */
  deleted?: boolean;
  /** emoji -> the actors who reacted. */
  reactions?: Record<string, string[]> | undefined;
  /**
   * Server-reported pin state for a group message. The Gateway always sends
   * the boolean (`pinned`, with `pinned_at`/`pinned_by`), so `false` is the
   * server's own answer rather than an absent field defaulted to "not pinned".
   */
  pinned?: boolean;
}

function asTime(value: unknown): string | null {
  if (value === null || value === undefined) return null;
  const raw = typeof value === "string" ? value.trim() : String(value);
  return raw ? raw : null;
}

/** Absent stays `null` — an unknown reaction set is not an empty one. */
function asReactions(value: unknown): Record<string, string[]> | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const out: Record<string, string[]> = {};
  for (const [emoji, actors] of Object.entries(value as Record<string, unknown>)) {
    if (Array.isArray(actors)) out[emoji] = actors.map((a) => String(a));
  }
  return out;
}

function asForwardedFrom(value: unknown): { room: string; sender: string } | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const rec = value as Record<string, unknown>;
  const room = rec.room == null ? "" : String(rec.room);
  const sender = rec.sender == null ? "" : String(rec.sender);
  if (!room && !sender) return null;
  return { room, sender };
}

function toMsg(m: Record<string, unknown>, i: number): ChatMsg {
  const edited = asTime(pick<unknown>(m, ["edited_at", "edited"], null));
  return {
    id: String(pick(m, ["id", "message_id"], `m-${i}-${Date.now()}`)),
    sender: String(pick(m, ["sender", "sender_name", "author", "bot", "role"], "?")),
    content: String(pick(m, ["content", "text", "message"], "")),
    at: asTime(pick<unknown>(m, ["created_at", "timestamp", "at", "time"], null)),
    kind: String(pick(m, ["intent", "kind", "message_type", "type"], "discussion")),
    read: pick<boolean | undefined>(m, ["read"], undefined),
    replyTo: pick<string | null>(m, ["reply_to"], null) ?? null,
    forwardedFrom: asForwardedFrom(pick<unknown>(m, ["forwarded_from"], null)),
    editedAt: edited,
    deleted: pick<boolean | undefined>(m, ["deleted"], false) === true,
    reactions: asReactions(pick<unknown>(m, ["reactions"], null)),
    pinned: pick<unknown>(m, ["pinned"], null) === true,
  };
}

/* ---------------- Group rooms (groups.py) ---------------- */

export interface Room {
  name: string;
  members: string[];
  status: string;
  messages: ChatMsg[];
}

// List helpers below propagate fetch failures (no catch → no fake `[]`):
// callers must render an "unavailable" state, never an empty success.

export async function listRooms(): Promise<Array<{ name: string; members: string[]; status: string }>> {
  const d = await get<unknown>("/groups");
  return asList(d, ["rooms", "groups", "data"]).map((g) => ({
    name: String(pick(g, ["name"], "")),
    members: Array.isArray(g.members) ? (g.members as string[]) : [],
    status: String(pick(g, ["status", "state"], "")),
  }));
}

export async function getRoom(name: string): Promise<Room> {
  const d = await get<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}`);
  const rec = (d.room ?? d) as Record<string, unknown>;
  return {
    name: String(pick(rec, ["name"], name)),
    members: Array.isArray(rec.members) ? (rec.members as string[]) : [],
    status: String(pick(rec, ["status", "state"], "")),
    messages: asList(rec.messages ?? rec.recent_messages ?? d.messages ?? [], ["messages"]).map((m, i) => toMsg(m, i)),
  };
}

/**
 * How many messages a room holds, as far as the server will report.
 *
 * The messages route caps a page at 1000, so a page shorter than the cap is
 * the exact count and a full page is only a lower bound — reported as `null`
 * (unknown) rather than as "1000".
 */
export async function roomMessageCount(name: string): Promise<number | null> {
  const d = await get<unknown>(`/groups/${encodeURIComponent(name)}/messages?limit=1000`);
  const rows = asList(d, ["messages", "data"]);
  return rows.length >= 1000 ? null : rows.length;
}

export async function createRoom(
  name: string,
  members: string[],
  options?: { project_id?: string; description?: string },
): Promise<void> {
  await send("/groups", "POST", {
    name,
    members,
    ...(options?.project_id ? { project_id: options.project_id } : {}),
    ...(options?.description ? { description: options.description } : {}),
  });
}

export async function postToRoom(
  name: string,
  sender: string,
  content: string,
  intent = "discussion",
  replyTo?: string | null,
): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/messages`, "POST", {
    sender,
    content,
    intent,
    ...(replyTo ? { reply_to: replyTo } : {}),
  });
}

/* ---------------- Message features (edit / delete / react / forward) -------- */

export async function editRoomMessage(name: string, messageId: string, content: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/messages/${encodeURIComponent(messageId)}`, "PATCH", { content });
}

export async function deleteRoomMessage(name: string, messageId: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/messages/${encodeURIComponent(messageId)}`, "DELETE");
}

/** Toggle one actor's reaction. Resolves only once the server confirmed the map. */
export async function reactToRoomMessage(
  name: string,
  messageId: string,
  actor: string,
  emoji: string,
): Promise<Record<string, string[]>> {
  const d = await send<Record<string, unknown>>(
    `/groups/${encodeURIComponent(name)}/messages/${encodeURIComponent(messageId)}/reactions`,
    "POST",
    // The groups route requires `reaction` and accepts `bot_name`; the old
    // {actor, emoji} shape was rejected with HTTP 422.
    { reaction: emoji, bot_name: actor },
  );
  return asReactions(d.reactions) ?? {};
}

export async function forwardRoomMessage(
  name: string,
  messageId: string,
  targetRoom: string,
  sender: string,
  content?: string | null,
): Promise<void> {
  // The route forwards to `to_group` only; the old target_room/sender/content
  // body was ignored, returning 200 without inserting the forwarded copy.
  await send(`/groups/${encodeURIComponent(name)}/messages/${encodeURIComponent(messageId)}/forward`, "POST", {
    to_group: targetRoom,
  });
}

export async function deleteRoom(name: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}`, "DELETE");
}

export async function startRoomRun(name: string, objective: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/runs`, "POST", { objective });
}

export async function listRoomRuns(name: string): Promise<Array<Record<string, unknown>>> {
  const d = await get<unknown>(`/groups/${encodeURIComponent(name)}/runs`);
  return asList(d, ["runs", "data"]);
}

export async function cancelRoomRun(name: string, runId: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/runs/${encodeURIComponent(runId)}/cancel`, "POST", {});
}

/* ---------------- Direct agent↔agent threads (agent_messages, thread-scoped) ---------------- */

export interface DmThread {
  id: string;
  peer: string;
  messages: ChatMsg[];
}

export async function listDmThreads(threadId: string, me = OPERATOR): Promise<DmThread[]> {
  // Roster failure propagates: without it we cannot tell "no direct threads"
  // apart from "the gateway never answered".
  const roster = await fetchRoster(threadId);
  const names = [...new Set([me, ...roster.map((r) => r.name)])].filter(Boolean).slice(0, 11);
  const all: Array<ChatMsg & { to: string }> = [];
  let failed = 0;
  await Promise.all(
    names.map(async (n) => {
      try {
        const inbox = await fetchInbox(threadId, n);
        for (const m of inbox) {
          // Carry the row's own stamp *and kind* through — the stamp was
          // hardcoded to "" (no time on DM bubbles) and the kind to
          // "message" (every DM rendered as an untyped note, so a decision
          // or warning never took its colour).
          all.push({ id: m.id, sender: m.from, content: m.content, at: m.createdAt, kind: m.kind, read: m.read, to: m.to });
        }
      } catch {
        /* per-agent tolerance: a single inbox may be inaccessible by design */
        failed += 1;
      }
    })
  );
  // One inaccessible mailbox is tolerable, but when EVERY read failed there
  // is no measurement behind an empty list: reject so the Direct list renders
  // its unavailable state instead of "No direct threads".
  if (names.length > 0 && failed === names.length) {
    throw new Error("Every direct-message mailbox read failed; the direct thread list is unavailable.");
  }
  const seen = new Set<string>();
  const byPeer = new Map<string, ChatMsg[]>();
  for (const m of all) {
    const key = `${m.id}::${m.sender}::${m.to}`;
    if (seen.has(key)) continue;
    seen.add(key);
    // Pair by the other participant; skip broadcasts with no clear peer.
    const peer = m.sender === me ? m.to : m.sender;
    if (!peer || peer === "?" || peer === "all") continue;
    if (!byPeer.has(peer)) byPeer.set(peer, []);
    byPeer.get(peer)!.push({ id: m.id, sender: m.sender, content: m.content, at: m.at, kind: m.kind, read: m.read, to: m.to });
  }
  return Array.from(byPeer.entries()).map(([peer, messages]) => ({
    id: `dm:${peer}`,
    peer,
    messages: messages.slice(-100),
  }));
}

export async function ensureRosterAgent(threadId: string, name: string): Promise<void> {
  try {
    await registerRosterAgent(threadId, name, "worker");
  } catch {
    /* already registered */
  }
}

/* ---------------- Presence (roster + company roll-call) ---------------- */

export interface PresenceEntry {
  name: string;
  status: string;
  detail: string;
}

export async function rollCall(): Promise<PresenceEntry[]> {
  // Failure propagates: an empty attendance would read as "nobody is here".
  const d = await get<unknown>("/company/attendance/status");
  return asList(d, ["heartbeats", "attendance", "agents", "data"]).map((a) => ({
    name: String(pick(a, ["name", "bot_name", "agent"], "")),
    status: String(pick(a, ["status", "state", "presence"], "unknown")),
    detail: String(pick(a, ["current_task", "active_task_id", "detail", "last_activity"], "")),
  }));
}

/* ---------------- Room roster (measured presence, per member) ------------- */

/**
 * The resolved presence states a room member can report.
 *
 * `unknown` is a real state and is not a failure: it means no owning system has
 * a record of that member. It is deliberately distinct from `offline`, which is
 * an observation.
 */
export type PresenceState = "online" | "busy" | "idle" | "offline" | "unknown";

export interface MemberPresence {
  name: string;
  /** `null` when the server reported no state word, never a defaulted "online". */
  state: PresenceState | null;
  /** Which system answered — lets the UI say why, instead of guessing. */
  source: string;
  activityAt: string | null;
  detail: string;
  role: string | null;
  displayName: string | null;
}

const PRESENCE_STATES: PresenceState[] = ["online", "busy", "idle", "offline", "unknown"];

function asPresenceState(value: unknown): PresenceState | null {
  const v = typeof value === "string" ? value.trim().toLowerCase() : "";
  // An unrecognised word is preserved as null, not snapped to a state the
  // server never claimed.
  return (PRESENCE_STATES as string[]).includes(v) ? (v as PresenceState) : null;
}

/**
 * Every member of a room with its measured presence state.
 *
 * This is the roster the group details panel renders. It reads the room's own
 * membership rather than the thread-scoped agent roster, which is empty for any
 * room the operator never opened as a thread — that mismatch is why every
 * participant previously rendered as `unknown`.
 */
export async function listRoomMembers(name: string): Promise<MemberPresence[]> {
  const d = await get<unknown>(`/groups/${encodeURIComponent(name)}/members`);
  return asList(d, ["members", "data"]).map((m) => ({
    name: String(pick(m, ["name", "bot_name"], "")),
    state: asPresenceState(pick(m, ["state", "status"], null)),
    source: String(pick(m, ["source"], "unresolved")),
    activityAt: asTime(pick<unknown>(m, ["activity_at", "last_active"], null)),
    detail: String(pick(m, ["detail"], "")),
    role: pick<string | null>(m, ["role"], null) ?? null,
    displayName: pick<string | null>(m, ["display_name"], null) ?? null,
  }));
}

/* ---------------- Nested groups: forest, roster, rules, lifecycle ------------- */

/**
 * Live activity for one room: who is working, on what, and who stopped.
 *
 * Rejects on error rather than resolving to an empty room, because an empty
 * activity list must mean "the server said nobody is working" and not "the call
 * failed" — those are opposite claims and the UI renders them differently.
 */
export async function roomActivity(name: string): Promise<RoomActivity> {
  return toRoomActivity(await get<unknown>(`/groups/${encodeURIComponent(name)}/activity`));
}

/**
 * Declare intent to work on a subject. Advisory: the server never refuses a
 * claim, so this cannot lose work to a wrong record. It answers with the
 * conflicts the caller's own claim now overlaps.
 */
export async function claimWork(
  name: string,
  botName: string,
  subject: string,
  opts: { kind?: string; intent?: string; detail?: string } = {},
): Promise<{ claim: Record<string, unknown>; conflicts: unknown[] }> {
  const body = {
    bot_name: botName,
    // The backend ClaimResource requires `resource`; the old body sent only
    // subject/kind/intent and every claim was rejected.
    resource: subject,
    subject,
    kind: opts.kind ?? "file",
    intent: opts.intent ?? "editing",
    detail: opts.detail ?? "",
  };
  const d = (await send(`/groups/${encodeURIComponent(name)}/claims`, "POST", body)) as Record<string, unknown>;
  return { claim: (d?.claim as Record<string, unknown>) ?? {}, conflicts: asList(d, ["conflicts"]) };
}

export async function releaseClaim(name: string, claimId: string, requesterBot: string): Promise<void> {
  await send(
    `/groups/${encodeURIComponent(name)}/claims/${encodeURIComponent(claimId)}?requester_bot=${encodeURIComponent(requesterBot)}`,
    "DELETE",
  );
}

/** Take over a claim abandoned by a confirmed-dead agent. */
export async function reclaimClaim(name: string, claimId: string, botName: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/claims/${encodeURIComponent(claimId)}/reclaim`, "POST", {
    bot_name: botName,
  });
}

/** Turn a crash verdict into available work. Idempotent on the server. */
export async function reconcileActivity(name: string): Promise<{ crashed: string[]; orphaned: unknown[]; announced: number }> {
  // The rich crash verdict (crashed/orphaned/announced) lives on the
  // coordination route, not on /activity/reconcile (which returns members/offline).
  const d = (await send(`/groups/${encodeURIComponent(name)}/reconcile`, "POST", {})) as Record<string, unknown>;
  return {
    crashed: asList(d, ["crashed"]).map((c) => String(c)),
    orphaned: asList(d, ["orphaned"]),
    announced: typeof d?.announced === "number" ? d.announced : 0,
  };
}

export async function deleteRoomCascade(name: string, cascade: boolean): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}?cascade=${cascade ? "true" : "false"}`, "DELETE");
}

/** Every room in the forest. Declared server-side before the `/{name}` catch-all. */
export async function groupTree(): Promise<TreeNode[]> {
  const d = await get<unknown>("/groups/tree");
  return asList(d, ["nodes", "data"]).map(toTreeNode);
}

function toTreeNode(n: Record<string, unknown>): TreeNode {
  const rawScope = (n.scope ?? {}) as Record<string, unknown>;
  // The tree endpoint reports the lifecycle word at the node's top level
  // (`state`/`status`); only the per-room scope route nests it under `scope`.
  // Without this fallback every node read as scope-unknown, so the Archived
  // scope could never match and archived rooms stayed inside All.
  const scopeState = rawScope.state ?? n.state ?? n.status;
  return {
    room_id: String(pick(n, ["room_id"], "")),
    name: String(pick(n, ["name"], "")),
    topic: String(pick(n, ["topic"], "")),
    summary: String(pick(n, ["summary"], "")),
    project_id: pick<string | null>(n, ["project_id"], null) ?? null,
    mode: String(pick(n, ["mode"], "")),
    moderator: pick<string | null>(n, ["moderator"], null) ?? null,
    message_count: Number(pick(n, ["message_count"], 0)) || 0,
    created_at: asTime(pick<unknown>(n, ["created_at"], null)),
    updated_at: asTime(pick<unknown>(n, ["updated_at"], null)),
    scope: toScope(
      scopeState === undefined ? rawScope : { ...rawScope, state: scopeState },
    ),
    child_count: Number(pick(n, ["child_count"], 0)) || 0,
    // Absent stays null: a tree node without both counts must not render as 0.
    direct_count: pick<number | null>(n, ["direct_count"], null),
    effective_count: pick<number | null>(n, ["effective_count"], null),
  };
}

function toScope(raw: Record<string, unknown>): RoomScope {
  return {
    room_id: String(pick(raw, ["room_id"], "")),
    parents: Array.isArray(raw.parents) ? (raw.parents as string[]) : [],
    authority_parent: pick<string | null>(raw, ["authority_parent"], null) ?? null,
    // Server-derived. Displayed verbatim, never recomputed here.
    path: String(pick(raw, ["path"], "")),
    depth: Number(pick(raw, ["depth"], 0)) || 0,
    // An absent `state` is not "active" — it is unknown. Defaulting to "active"
    // would paint a room nobody could read as a live conversation. Unknown
    // strings are also null, not guessed: snapping a future state to a known
    // one would mislabel it.
    state: ((): RoomScope["state"] => {
      const s = raw.state;
      return s === "draft" || s === "active" || s === "parked" || s === "archived" || s === "dissolved"
        ? s
        : null;
    })(),
    inbound: String(pick(raw, ["inbound"], "parent")) as RoomScope["inbound"],
    outbound: String(pick(raw, ["outbound"], "none")) as RoomScope["outbound"],
    max_hop: Number(pick(raw, ["max_hop"], 3)) || 3,
    // An absent flag is not a disabled one; only a literal `false` turns it off.
    mark_relayed: pick<boolean | undefined>(raw, ["mark_relayed"], undefined) !== false,
  };
}

function asNumberList(value: unknown): string[] {
  return Array.isArray(value) ? value.map((v) => String(v)) : [];
}

/** The room's membership split by origin. Both counts always travel together. */
export async function roomRoster(name: string): Promise<RoomRoster> {
  const d = await get<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}/roster`);
  const asStrings = (v: unknown) => asNumberList(v);
  return {
    room_id: String(pick(d, ["room_id"], "")),
    direct: asStrings(d.direct),
    rule_matched: asStrings(d.rule_matched),
    inherited: asStrings(d.inherited),
    inherited_from: Object.fromEntries(
      Object.entries((d.inherited_from as Record<string, unknown>) ?? {}).map(([k, v]) => [k, asStrings(v)]),
    ),
    rule_sources: Object.fromEntries(
      Object.entries((d.rule_sources as Record<string, unknown>) ?? {}).map(([k, v]) => [k, asStrings(v)]),
    ),
    excluded: asStrings(d.excluded),
    expired: asStrings(d.expired),
    effective: asStrings(d.effective),
    effective_count: Number(pick(d, ["effective_count"], 0)) || 0,
    direct_count: Number(pick(d, ["direct_count"], 0)) || 0,
    scope: toScope((d.scope ?? {}) as Record<string, unknown>),
    rules: asList({ rules: d.rules }, ["rules"]).map(
      (r): MembershipRule => ({
        id: String(pick(r, ["id"], "")),
        field: String(pick(r, ["field"], "role")) as MembershipRule["field"],
        op: String(pick(r, ["op"], "eq")) as MembershipRule["op"],
        value: String(pick(r, ["value"], "")),
        enabled: pick<boolean | undefined>(r, ["enabled"], undefined) !== false,
        label: String(pick(r, ["label"], "")),
      }),
    ),
  };
}

export async function createSubgroup(
  parent: string,
  body: { name: string; topic?: string; summary?: string; members?: string[]; inherit?: boolean },
): Promise<void> {
  await send(`/groups/${encodeURIComponent(parent)}/subgroups`, "POST", {
    name: body.name,
    topic: body.topic ?? "",
    summary: body.summary ?? "",
    ...(body.members?.length ? { members: body.members } : {}),
    inherit: body.inherit ?? true,
  });
}

export async function listChildren(name: string): Promise<string[]> {
  const d = await get<unknown>(`/groups/${encodeURIComponent(name)}/children`);
  return asList(d, ["children", "data"]).map((c) => String(pick(c, ["name"], "")));
}

export async function roomBreadcrumbs(name: string): Promise<Breadcrumb[]> {
  const d = await get<unknown>(`/groups/${encodeURIComponent(name)}/ancestors`);
  return asList(d, ["breadcrumbs"]).map((b) => ({
    room_id: String(pick(b, ["room_id"], "")),
    name: String(pick(b, ["name"], "")),
    path: String(pick(b, ["path"], "")),
    depth: Number(pick(b, ["depth"], 0)) || 0,
    inherited_count: Number(pick(b, ["inherited_count"], 0)) || 0,
  }));
}

export async function setRoomLifecycle(name: string, state: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/lifecycle`, "PATCH", { state });
}

export async function setRoomPolicy(
  name: string,
  body: { inbound?: string; outbound?: string; max_hop?: number; authority_parent?: string | null; clear_authority?: boolean },
): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/policy`, "PATCH", body);
}

export async function moveGroup(name: string, parent: string | null): Promise<void> {
  // The route reads a single `parent` group name. The old `parents` array was
  // silently ignored, so a move left the group where it was.
  await send(`/groups/${encodeURIComponent(name)}/move`, "POST", {
    parent: parent && parent.trim() ? parent.trim() : null,
  });
}

export async function promoteGroup(name: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/promote`, "POST", {});
}

/**
 * Merge every direct child into this room. Resolves with the server's own
 * report, because a partial merge says "merged 3 of 4" — never a bare success.
 */
export async function mergeGroups(name: string): Promise<Record<string, unknown>> {
  return send<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}/merge`, "POST", {});
}

export async function addRoomMember(
  name: string,
  botName: string,
  body: { from_room?: string | null; expires_at?: string | null } = {},
): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/members`, "POST", {
    bot_name: botName,
    ...(body.from_room ? { from_room: body.from_room } : {}),
    ...(body.expires_at ? { expires_at: body.expires_at } : {}),
  });
}

export async function removeRoomMember(name: string, botName: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/members/${encodeURIComponent(botName)}`, "DELETE");
}

export async function setMemberExcluded(name: string, botName: string, excluded: boolean): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/members/${encodeURIComponent(botName)}/exclude`, "POST", { excluded });
}

/** Declare a rule and learn what it matches, in one round trip. */
export async function addRoomRule(
  name: string,
  body: { field: string; op: string; value: string; enabled?: boolean; label?: string },
): Promise<RulePreview> {
  const d = await send<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}/rules`, "POST", {
    ...body,
    enabled: body.enabled ?? true,
    label: body.label ?? "",
  });
  return {
    id: String(pick(d, ["id"], "")),
    field: String(pick(d, ["field"], "role")) as MembershipRule["field"],
    op: String(pick(d, ["op"], "eq")) as MembershipRule["op"],
    value: String(pick(d, ["value"], "")),
    enabled: pick<boolean | undefined>(d, ["enabled"], undefined) !== false,
    label: String(pick(d, ["label"], "")),
    matches: Number(pick(d, ["matches"], 0)) || 0,
    matched_names: asNumberList(d.matched_names),
  };
}

export async function removeRoomRule(name: string, ruleId: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/rules/${encodeURIComponent(ruleId)}`, "DELETE");
}

/** Who each rule matches right now — before it is trusted to populate a room. */
export async function previewRoomRules(name: string): Promise<{ rules: RulePreview[]; valid_fields: string[]; valid_ops: string[] }> {
  const d = await get<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}/rules/preview`);
  return {
    rules: asList(d, ["rules"]).map(
      (r): RulePreview => ({
        id: String(pick(r, ["id"], "")),
        field: String(pick(r, ["field"], "role")) as MembershipRule["field"],
        op: String(pick(r, ["op"], "eq")) as MembershipRule["op"],
        value: String(pick(r, ["value"], "")),
        enabled: pick<boolean | undefined>(r, ["enabled"], undefined) !== false,
        label: String(pick(r, ["label"], "")),
        matches: Number(pick(r, ["matches"], 0)) || 0,
        matched_names: asNumberList(r.matched_names),
      }),
    ),
    valid_fields: asNumberList(d.valid_fields),
    valid_ops: asNumberList(d.valid_ops),
  };
}

/* ---------------- Read tracking (SurrealDB read_cursor via /api/cursors/comm) ---------------- */

import { listReadCursors, saveReadCursor } from "./preferences";

const seenCache: Record<string, string> = {};
let seenHydrated = false;

export async function hydrateSeenCursors(): Promise<void> {
  seenHydrated = true;
  const cursors = await listReadCursors("comm");
  for (const c of cursors) {
    if (c.scope_id && c.seen_at) {
      seenCache[c.scope_id] = c.seen_at;
    }
  }
}

export function unreadCount(convId: string, messages?: ChatMsg[] | null): number {
  if (!seenHydrated && typeof window !== "undefined") {
    seenHydrated = true;
    void hydrateSeenCursors();
  }
  if (!messages || !Array.isArray(messages) || messages.length === 0) return 0;
  const seen = seenCache[convId];
  if (!seen) return Math.min(messages.length, 99);
  const idx = messages.findIndex((m) => m.id === seen);
  return idx < 0 ? 0 : messages.length - idx - 1;
}

export function markSeen(convId: string, messages?: ChatMsg[] | null): void {
  if (!messages || !Array.isArray(messages) || messages.length === 0) return;
  const lastId = messages.at(-1)?.id;
  if (lastId === undefined) return;
  seenCache[convId] = lastId;
  seenHydrated = true;
  void saveReadCursor("comm", convId, lastId);
}

/* ---------------- Message kinds (structured A2A layer) ---------------- */

/**
 * The room's intent vocabulary.
 *
 * Mirrors `alpha.groups.room.MessageIntent` on the server — all eighteen
 * values, in the order `VALID_INTENTS` declares them ("the order a picker
 * should offer them"). This list previously declared its own thirteen kinds
 * while the router validated against a separate six-value tuple, so seven of
 * the options in the composer — including `decision`, sent by "Post as group
 * decision" — were rejected with a 422; the five harness-native intents
 * (`proposal`, `vote`, `action`, `pass`, `card_update`) were then missing from
 * the picker entirely. A kind added server-side must be added here too —
 * there is no intents endpoint to read it from.
 */
export const MESSAGE_KINDS = [
  // harness-native
  "discussion",
  "proposal",
  "vote",
  "action",
  "pass",
  "card_update",
  // typed A2A layer
  "question",
  "answer",
  "request",
  "status",
  "handoff",
  "decision",
  "blocker",
  "warning",
  "approval_request",
  "escalation",
  "task_assignment",
  "task_completion",
] as const;

export type MessageKind = (typeof MESSAGE_KINDS)[number];

/**
 * Envelope kinds for direct agent↔agent messages. Mirrors
 * `alpha.subagents.messaging.MESSAGE_KINDS` — a *separate* vocabulary from the
 * group intents above (`blocker`/`discussion` are rejected on the DM route and
 * `incident`/`review` are rejected on the group route), so the composer picks
 * from whichever list the open conversation actually accepts.
 */
export const DM_MESSAGE_KINDS = [
  "message",
  "request",
  "task_assignment",
  "task_handoff",
  "question",
  "answer",
  "status",
  "progress",
  "warning",
  "incident",
  "recovery",
  "decision",
  "approval",
  "escalation",
  "result",
  "review",
] as const;

export type DmMessageKind = (typeof DM_MESSAGE_KINDS)[number];

/** Emoji the room accepts for a reaction; mirrors `alpha.groups.room.REACTION_EMOJI`. */
export const REACTION_EMOJI = ["👍", "👎", "🎉", "🚀", "👀", "❤️", "🔥", "🤔"] as const;

export function kindTone(kind: string): "blue" | "amber" | "green" | "gray" {
  if (["blocker", "warning", "escalation"].includes(kind)) return "amber";
  if (["decision", "task_completion", "answer"].includes(kind)) return "green";
  if (kind !== "discussion") return "blue";
  return "gray";
}


// ---------------------------------------------------------------------------
// Advanced room surface: live events, polls, broadcast mode, templates.
// ---------------------------------------------------------------------------

/** One durable room poll (kv-backed server side, live via SSE). */
export interface RoomPoll {
  id: string;
  room: string;
  question: string;
  options: string[];
  votes: Record<string, number>;
  created_by: string;
  created_at: string;
  closed: boolean;
}

export interface RoomTemplateInfo {
  key: string;
  name: string;
  description: string;
  suggested_members: string[];
  broadcast: boolean;
}

/**
 * Subscribe to one room's live events (same-origin SSE).
 *
 * Events carry `type`: message | edited | deleted | reaction | pinned |
 * unpinned | members | typing | poll | poll_vote | poll_closed | mode |
 * created. A `resync` event means the stream dropped frames and the caller
 * should refetch the room. `onStatus` reports connecting/online/offline and
 * `onReopen` is called after every successful reconnection. Returns the close
 * function.
 */
export function subscribeRoomEvents(
  name: string,
  onEvent: (event: Record<string, unknown>) => void,
  onStatus?: (status: SseChannelStatus) => void,
  onReopen?: () => void,
): () => void {
  return subscribeSseChannel({
    url: `${ROOM_SSE_BASE}/groups/${encodeURIComponent(name)}/stream`,
    events: ["room_event", "resync"],
    onEvent: (type, data) => {
      if (type === "resync") {
        onEvent({ type: "resync", room: name });
        return;
      }
      if (data && typeof data === "object" && !Array.isArray(data)) {
        onEvent(data as Record<string, unknown>);
      }
      // A malformed frame is skipped, not fatal.
    },
    ...(onStatus ? { onStatus } : {}),
    // A reconnect is not proof that no events were missed; refetch the room.
    onReopen: onReopen ?? (() => onEvent({ type: "resync", room: name })),
  });
}

/** Announce (or retract) that `botName` is typing in the room. */
export async function setRoomTyping(name: string, botName: string, isTyping: boolean): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/typing`, "POST", {
    bot_name: botName,
    is_typing: isTyping,
  });
}

export async function listRoomPolls(name: string): Promise<RoomPoll[]> {
  const data = await get<unknown>(`/groups/${encodeURIComponent(name)}/polls`);
  return asList(data, ["polls"]) as unknown as RoomPoll[];
}

export async function createRoomPoll(
  name: string,
  question: string,
  options: string[],
  createdBy?: string,
): Promise<RoomPoll> {
  const data = (await send<Record<string, unknown>>(`/groups/${encodeURIComponent(name)}/polls`, "POST", {
    question,
    options,
    ...(createdBy ? { created_by: createdBy } : {}),
  })) as { poll?: RoomPoll };
  return data.poll as RoomPoll;
}

export async function voteRoomPoll(
  name: string,
  pollId: string,
  choice: number,
  voter?: string,
): Promise<RoomPoll | null> {
  const data = (await send<Record<string, unknown>>(
    `/groups/${encodeURIComponent(name)}/polls/${encodeURIComponent(pollId)}/vote`,
    "POST",
    { choice, ...(voter ? { voter } : {}) },
  )) as { poll?: RoomPoll };
  return data.poll ?? null;
}

export async function closeRoomPoll(name: string, pollId: string, actor?: string): Promise<RoomPoll | null> {
  const data = (await send<Record<string, unknown>>(
    `/groups/${encodeURIComponent(name)}/polls/${encodeURIComponent(pollId)}/close`,
    "POST",
    { ...(actor ? { actor } : {}) },
  )) as { poll?: RoomPoll };
  return data.poll ?? null;
}

/** Post a structured escalation into the room (needs-you surface). */
export async function escalateRoom(name: string, subject: string, from?: string): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/escalate`, "POST", {
    subject,
    ...(from ? { from } : {}),
  });
}

/** Put the room into (or out of) broadcast mode: only leads may post. */
export async function setRoomMode(name: string, mode: "broadcast" | "open"): Promise<void> {
  await send(`/groups/${encodeURIComponent(name)}/mode`, "PUT", { mode });
}

export async function listRoomTemplates(): Promise<RoomTemplateInfo[]> {
  const data = await get<unknown>("/groups/templates");
  return asList(data, ["templates"]) as unknown as RoomTemplateInfo[];
}

/** Provision a room from a template: members, mode, description, wiring. */
export async function createRoomFromTemplate(input: {
  template: string;
  name: string;
  members?: string[];
  project_id?: string;
}): Promise<Record<string, unknown>> {
  return send("/groups/from-template", "POST", input);
}

/** Mark one message read by the operator (durable read receipt). */
export async function markRoomMessageRead(name: string, messageId: string): Promise<void> {
  await send(
    `/groups/${encodeURIComponent(name)}/messages/${encodeURIComponent(messageId)}/read`,
    "POST",
    {},
  );
}
