import { get } from "./http";

/**
 * Client for the append-only audit trail (`GET /api/audit`, `GET /api/audit/{id}`).
 *
 * The trail already exists in the database (185 events on the audited
 * installation) but nothing in the UI read it. The one contract that matters
 * here is honesty about absence: optional wire fields stay `null` instead of
 * being flattened to `""`, and a payload without `data` is rejected rather than
 * rendered as "no audit events" (which would be a claim the server never made).
 */

/** The audit kinds the server accepts as a filter (`AuditKind::parse`). */
export const AUDIT_KINDS = ["agent_run", "tool_action", "message"] as const;
export type AuditKind = (typeof AUDIT_KINDS)[number];

export interface AuditEvent {
  seq: number;
  id: string;
  at: string;
  kind: string;
  outcome: string;
  action: string;
  actor: string;
  actorId: string;
  agentId: string | null;
  sessionId: string | null;
  runId: string | null;
  toolName: string | null;
  toolCallId: string | null;
  summary: string;
  sourceId: string;
  sourceSequence: number;
  detail: string | null;
}

export interface AuditPage {
  events: AuditEvent[];
  cursor: number;
  latest: number;
  schemaVersion: number;
}

export interface AuditQuery {
  /** Cursor: only events after this sequence are returned. */
  after?: number;
  limit?: number;
  kind?: string;
  /** Ask for the newest rows instead of the cursor window. */
  recent?: boolean;
}

function optionalString(value: unknown): string | null {
  if (value === null || value === undefined || value === "") return null;
  return String(value);
}

function finiteNumber(value: unknown, fallback: number): number {
  const n = Number(value);
  return Number.isFinite(n) ? n : fallback;
}

export function normalizeAuditEvent(raw: Record<string, unknown>): AuditEvent {
  return {
    seq: finiteNumber(raw.seq, 0),
    id: String(raw.id ?? ""),
    at: String(raw.at ?? ""),
    kind: String(raw.kind ?? "unknown"),
    outcome: String(raw.outcome ?? "unknown"),
    action: String(raw.action ?? ""),
    actor: String(raw.actor ?? ""),
    actorId: String(raw.actor_id ?? ""),
    agentId: optionalString(raw.agent_id),
    sessionId: optionalString(raw.session_id),
    runId: optionalString(raw.run_id),
    toolName: optionalString(raw.tool_name),
    toolCallId: optionalString(raw.tool_call_id),
    summary: String(raw.summary ?? ""),
    sourceId: String(raw.source_id ?? ""),
    sourceSequence: finiteNumber(raw.source_sequence, 0),
    detail: optionalString(raw.detail),
  };
}

export function normalizeAuditPage(raw: unknown): AuditPage {
  const body = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  if (!Array.isArray(body.data)) {
    throw new Error("audit response is missing its data list");
  }
  return {
    events: body.data
      .filter((row): row is Record<string, unknown> => Boolean(row) && typeof row === "object")
      .map(normalizeAuditEvent),
    cursor: finiteNumber(body.cursor, 0),
    latest: finiteNumber(body.latest, 0),
    schemaVersion: finiteNumber(body.schema_version, 0),
  };
}

export async function fetchAuditEvents(query: AuditQuery = {}): Promise<AuditPage> {
  const params = new URLSearchParams();
  if (query.after !== undefined) params.set("after", String(query.after));
  if (query.limit !== undefined) params.set("limit", String(query.limit));
  if (query.kind) params.set("kind", query.kind);
  if (query.recent) params.set("recent", "true");
  const suffix = params.toString();
  return normalizeAuditPage(await get<unknown>(`/audit${suffix ? `?${suffix}` : ""}`));
}

export async function fetchAuditEvent(id: string): Promise<AuditEvent> {
  const raw = await get<Record<string, unknown>>(`/audit/${encodeURIComponent(id)}`);
  return normalizeAuditEvent(raw ?? {});
}

/** Human label for a wire kind; unknown kinds are shown verbatim, not hidden. */
export function auditKindLabel(kind: string): string {
  switch (kind) {
    case "agent_run":
      return "Agent run";
    case "tool_action":
      return "Tool action";
    case "message":
      return "Message";
    default:
      return kind || "unknown";
  }
}

/** Badge tone per outcome. Failures are red, never a neutral gray. */
export function auditOutcomeTone(outcome: string): "green" | "amber" | "red" | "blue" | "gray" {
  switch (outcome) {
    case "succeeded":
      return "green";
    case "started":
      return "blue";
    case "failed":
    case "timed_out":
      return "red";
    case "cancelled":
    case "blocked":
      return "amber";
    default:
      return "gray";
  }
}
