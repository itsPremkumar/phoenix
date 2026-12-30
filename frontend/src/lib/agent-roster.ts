/**
 * Agent roster client.
 *
 * Routes (Gateway-relative; the API client prepends `/api`):
 *
 *   GET    /bots/roster                  -> { agents: [...], sections: [...], hidden_count, read_at }
 *   PATCH  /bots/{name}/roster           body { section_id?, hidden?, pinned?, sort_order?, is_default? }
 *                                          -> one agent row
 *   GET    /bot-sections                -> [ { id, name, sort_order } ]
 *   POST   /bot-sections                body { name } -> one section
 *   PATCH  /bot-sections/{id}           body { name?, sort_order? } -> one section
 *   DELETE /bot-sections/{id}           -> 204
 *
 * Honesty rules this client enforces:
 *
 *  - A failed read rejects with the server's reason. It never resolves to an
 *    empty roster, so the UI can tell "the fleet is empty" from "the read
 *    failed". A 200 with an unreadable body (or a legacy `{ bots: [...] }`
 *    shape) is rejected too, instead of parsing to an empty roster.
 *  - `unread_count` is parsed as `number | null`: an absent or unreadable
 *    count stays `null` ("not reported"), never `0`.
 *  - Presentation fields the roster does not send are left at their honest
 *    neutral values (`statusReported: false`, `title: null`, ...), never
 *    invented from the bot name.
 */

import type { AgentRosterItem, AgentStatus, AttentionKind } from "@/types/agents";
import {
  asRecord,
  entity,
  measuredCount,
  objectOr,
  optBool,
  optNum,
  optStr,
  rows,
} from "./api-envelope";
import { get, send } from "./http";

/** Gateway-relative root of the roster and per-agent routes. */
const ROSTER_BASE = "/bots";

/** Gateway-relative root of the section routes. */
const SECTIONS_BASE = "/bot-sections";

/** One agent section ("Team", "Workshop", ...), ordered by `sortOrder`. */
export interface AgentSection {
  id: string;
  name: string;
  sortOrder: number;
}

/** One coherent read of the roster: rows, sections, and when it was taken. */
export interface AgentRosterSnapshot {
  agents: AgentRosterItem[];
  sections: AgentSection[];
  hiddenCount: number;
  readAt: string;
}

/** The roster fields a caller may write back (camelCase view-model names). */
type AgentRosterPatch = Partial<
  Pick<AgentRosterItem, "sectionId" | "hidden" | "pinned" | "sortOrder" | "isDefault">
>;

const AGENT_STATUSES: readonly AgentStatus[] = [
  "online",
  "busy",
  "attention",
  "error",
  "offline",
  "paused",
];

const ATTENTION_KINDS: readonly AttentionKind[] = [
  "approval",
  "input",
  "failure",
  "running",
  "unread",
];

/**
 * Every key the roster envelope may carry. At least one must be present for
 * the body to be a roster at all.
 */
const ROSTER_PAYLOAD_KEYS = ["agents", "sections", "hidden_count", "read_at"] as const;

function isAgentStatus(value: unknown): value is AgentStatus {
  return typeof value === "string" && (AGENT_STATUSES as readonly string[]).includes(value);
}

function isAttentionKind(value: unknown): value is AttentionKind {
  return typeof value === "string" && (ATTENTION_KINDS as readonly string[]).includes(value);
}

/**
 * Parse one roster row. Returns `null` for a row without a usable name: an
 * agent that cannot be named cannot be keyed or opened, and pretending it is
 * called "unknown" would make two broken rows collide.
 */
function parseAgent(raw: unknown): AgentRosterItem | null {
  const row = asRecord(raw);
  if (!row) return null;
  const name = optStr(row["name"]);
  if (!name) return null;
  const status = isAgentStatus(row["status"]) ? row["status"] : null;
  const attentionKind = isAttentionKind(row["attention_kind"]) ? row["attention_kind"] : null;
  return {
    name,
    displayName: optStr(row["display_name"]) ?? name,
    title: optStr(row["title"]),
    description: optStr(row["description"]),
    avatar: optStr(row["avatar"]),
    status: status ?? "offline",
    // A status nobody sent is not a live status: keep it visibly unreported.
    statusReported: optBool(row["status_reported"]) ?? status !== null,
    machine: optStr(row["machine"]),
    sectionId: optStr(row["section_id"]),
    hidden: optBool(row["hidden"]) ?? false,
    pinned: optBool(row["pinned"]) ?? false,
    isDefault: optBool(row["is_default"]) ?? false,
    sortOrder: optNum(row["sort_order"]) ?? 0,
    // `null` means the server did not report a count; `0` means it measured 0.
    unreadCount: measuredCount(row["unread_count"]),
    attentionKind,
    lastActive: optStr(row["last_active"]),
  };
}

/** Parse one section row; a section without an id cannot be addressed. */
function parseAgentSection(raw: unknown): AgentSection | null {
  const row = asRecord(raw);
  if (!row) return null;
  const id = optStr(row["id"]);
  if (!id) return null;
  return {
    id,
    // The id is a truthful stand-in for a missing name, never an invented one.
    name: optStr(row["name"]) ?? id,
    sortOrder: optNum(row["sort_order"]) ?? 0,
  };
}

/** Parse the `GET /bots/roster` body into the view model. */
export function parseAgentRoster(body: unknown): AgentRosterSnapshot {
  const raw = objectOr(entity(body, ["roster", "data"]));
  // A readable roster always carries at least one of these keys. Without this
  // guard a 200 with junk - or the legacy `{ bots: [...] }` body - would parse
  // to an empty roster and render "No agents yet", the exact lie the brief
  // forbids. Alternative envelopes (`{roster: ...}`, `{data: ...}`) are
  // unwrapped above and still accepted.
  if (!ROSTER_PAYLOAD_KEYS.some((key) => key in raw)) {
    throw new Error(
      `the roster read answered with an unreadable body: expected one of ${ROSTER_PAYLOAD_KEYS.join(", ")}`,
    );
  }
  const agents = rows(raw["agents"])
    .map(parseAgent)
    .filter((agent): agent is AgentRosterItem => agent !== null);
  const sections = rows(raw["sections"])
    .map(parseAgentSection)
    .filter((section): section is AgentSection => section !== null);
  const reportedHidden = measuredCount(raw["hidden_count"]);
  return {
    agents,
    sections,
    // A missing count is derived from the rows that were actually read; it is
    // never defaulted to zero.
    hiddenCount: reportedHidden ?? agents.filter((agent) => agent.hidden).length,
    readAt: optStr(raw["read_at"]) ?? "",
  };
}

/** Map the camelCase patch onto the API's snake_case body, key by key. */
function rosterPatchBody(patch: AgentRosterPatch): Record<string, unknown> {
  const body: Record<string, unknown> = {};
  // `section_id` must be sent as an explicit `null` to move a bot out of a
  // section, so presence is checked with `in`, not against `undefined`.
  if ("sectionId" in patch) body["section_id"] = patch.sectionId ?? null;
  if (patch.hidden !== undefined) body["hidden"] = patch.hidden;
  if (patch.pinned !== undefined) body["pinned"] = patch.pinned;
  if (patch.sortOrder !== undefined) body["sort_order"] = patch.sortOrder;
  if (patch.isDefault !== undefined) body["is_default"] = patch.isDefault;
  return body;
}

function requireAgent(raw: unknown): AgentRosterItem {
  const agent = parseAgent(raw);
  if (!agent) throw new Error("the roster update answered without a readable agent");
  return agent;
}

function requireSection(raw: unknown): AgentSection {
  const section = parseAgentSection(raw);
  if (!section) throw new Error("the section request answered without a readable section");
  return section;
}

/** The whole roster. Rejects with the server's reason; never resolves empty on failure. */
export async function fetchAgentRoster(): Promise<AgentRosterSnapshot> {
  return parseAgentRoster(await get<unknown>(`${ROSTER_BASE}/roster`));
}

/** Apply one partial roster update and return the stored row. */
export async function updateAgentRoster(
  name: string,
  patch: AgentRosterPatch,
): Promise<AgentRosterItem> {
  const body = await send<unknown>(
    `${ROSTER_BASE}/${encodeURIComponent(name)}/roster`,
    "PATCH",
    rosterPatchBody(patch),
  );
  return requireAgent(body);
}

export async function createAgentSection(name: string): Promise<AgentSection> {
  return requireSection(await send<unknown>(SECTIONS_BASE, "POST", { name }));
}

export async function renameAgentSection(id: string, name: string): Promise<AgentSection> {
  return requireSection(
    await send<unknown>(`${SECTIONS_BASE}/${encodeURIComponent(id)}`, "PATCH", { name }),
  );
}

export async function deleteAgentSection(id: string): Promise<void> {
  await send(`${SECTIONS_BASE}/${encodeURIComponent(id)}`, "DELETE");
}
