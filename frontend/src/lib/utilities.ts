import { get, send } from "./http";

/**
 * The utility surfaces the retired `apps/web` console provided and the Next.js
 * workspace did not yet: the tool catalogue, cross-session search, the learning
 * graph and interrupted-run recovery.
 *
 * These are read-mostly diagnostics, which is why they share one module and one
 * view rather than four more tabs in an already dense navigation.
 */

export interface ToolSpec {
  name: string;
  description: string;
  risk: string;
  categories?: string[];
}

export interface Toolset {
  name: string;
  description: string;
  enabled: boolean;
  /** Present on the active summary, which lists the tools a set contributes. */
  tools?: string[];
}

/** What the model can actually see, and what sits behind the tool-search bridge. */
export interface VisibleTools {
  visible: string[];
  deferred: string[];
  tool_search: string;
}

interface SearchHit {
  message_id: string;
  thread_id: string;
  role: string;
  content: string;
  created_at: string;
  score: number;
  truncated: boolean;
}

interface SearchSessionRow {
  thread_id: string;
  title: string | null;
  message_count: number;
  last_message_at: string;
  demoted: boolean;
}

export interface SearchResults {
  hits: SearchHit[];
  sessions: SearchSessionRow[];
  strategy: string;
  scanned: number;
}

interface LearningNode {
  id: string;
  label: string;
  kind: string;
  category: string;
  use_count: number;
  agent_created: boolean;
}

interface LearningEdge {
  from: string;
  to: string;
  relation: string;
  weight: number;
}

/**
 * Counter table on the learning-graph payload. The panel reads these five
 * counters by name; anything else the server adds stays reachable through the
 * index signature without being guessed at.
 */
export interface LearningGraphStats {
  nodes?: number;
  edges?: number;
  linked_nodes?: number;
  agent_created?: number;
  categories?: number;
  [key: string]: number | undefined;
}

export interface LearningGraph {
  nodes: LearningNode[];
  edges: LearningEdge[];
  stats: LearningGraphStats;
}

export interface RecoveryRun {
  id: string;
  state: string;
  error?: string | null;
  latest_event?: { kind?: string | null; message?: string | null } | null;
}

export async function fetchTools(): Promise<ToolSpec[]> {
  // The relay serves this route in the shared contract's envelope (`{tools}`),
  // not the runtime's own (`{data}`); read both so a direct runtime read works too.
  const payload = await get<{ data?: ToolSpec[]; tools?: ToolSpec[] }>("/tools");
  return payload?.tools ?? payload?.data ?? [];
}

export async function fetchToolsets(): Promise<{ known: Toolset[]; active: Toolset[] }> {
  const payload = await get<{ data?: Toolset[]; active?: Toolset[] }>("/toolsets");
  return { known: payload?.data ?? [], active: payload?.active ?? [] };
}

export async function fetchVisibleTools(): Promise<VisibleTools> {
  const payload = await get<Partial<VisibleTools>>("/tools/visible");
  return {
    visible: payload?.visible ?? [],
    deferred: payload?.deferred ?? [],
    tool_search: payload?.tool_search ?? "unknown",
  };
}

/**
 * Search messages and sessions.
 *
 * The runtime answers a failed search with `{error}` under HTTP 200, so the
 * error has to be surfaced here: passed through, it would render as "nothing
 * matched", which is a different and false statement.
 */
export async function searchSessions(query: string): Promise<SearchResults> {
  const payload = await get<{ data?: SearchResults; error?: string }>(
    `/sessions/search?query=${encodeURIComponent(query)}`,
  );
  if (payload?.error) {
    throw new Error(payload.error);
  }
  const data = payload?.data;
  return {
    hits: data?.hits ?? [],
    sessions: data?.sessions ?? [],
    strategy: data?.strategy ?? "not reported",
    scanned: data?.scanned ?? 0,
  };
}

export async function fetchLearningGraph(): Promise<LearningGraph> {
  const payload = await get<{ data?: LearningGraph }>("/learning/graph");
  return {
    nodes: payload?.data?.nodes ?? [],
    edges: payload?.data?.edges ?? [],
    stats: payload?.data?.stats ?? {},
  };
}

export async function fetchRecoveryRuns(): Promise<RecoveryRun[]> {
  const payload = await get<{ data?: RecoveryRun[] }>("/runs/recovery");
  return payload?.data ?? [];
}

export async function resumeRun(id: string): Promise<void> {
  await send(`/runs/${encodeURIComponent(id)}/resume`, "POST");
}

/**
 * A pending tool-call approval.
 *
 * This is the governance gate for a tool the agent wants to run: the decision is
 * bound to one call, and the run only continues once the call is decided *and* a
 * resume is requested.
 */
export interface PendingApproval {
  id: string;
  run_id: string;
  thread_id: string;
  tool: string;
  call_id: string;
  argument_digest: string;
  risk: string;
  reason: string | null;
  state: string;
  decision_scope: string | null;
  created_at: string;
  expires_at: string | null;
  decided_at: string | null;
  actor: string | null;
}

export async function fetchPendingApprovals(): Promise<PendingApproval[]> {
  const payload = await get<{ data?: PendingApproval[] }>("/approvals");
  return payload?.data ?? [];
}

/** Pending and decided exact calls; decisions stay visible until continuation. */
export async function fetchApprovalReview(): Promise<PendingApproval[]> {
  const payload: unknown = await get("/approvals/review");
  return approvalReviewFromResponse(payload);
}

function approvalReviewFromResponse(payload: unknown): PendingApproval[] {
  if (
    !payload ||
    typeof payload !== "object" ||
    !Array.isArray((payload as { data?: unknown }).data)
  ) {
    throw new Error("The runtime returned an unreadable approval review list.");
  }
  return (payload as { data: unknown[] }).data.map(approvalFromResponse);
}

/** Confirm a pause using owner-scoped inventory and the exact run, not error prose. */
export async function confirmApprovalPause(
  threadId: string,
  runId: string,
  read: (path: string, timeoutMs?: number) => Promise<unknown> = get,
): Promise<PendingApproval | null> {
  const rows = approvalReviewFromResponse(await read("/approvals/review", 5000));
  const matching = rows.filter(
    (row) =>
      row.thread_id === threadId &&
      row.run_id === runId &&
      (canDecideApproval(row) || canResumeApproval(row)),
  );
  if (matching.length !== 1) return null;
  const approval = matching[0];
  if (!approval) return null;
  const run = await read(`/runs/${encodeURIComponent(runId)}`, 5000);
  if (!run || typeof run !== "object")
    throw new Error("The runtime returned an unreadable approval run.");
  const record = run as Record<string, unknown>;
  if (record["id"] !== runId || record["thread_id"] !== threadId) {
    throw new Error("The runtime did not confirm the approval's exact run and thread.");
  }
  const expected = approval.state === "pending" ? "awaiting_approval" : "ready";
  return record["state"] === expected && record["cancel_requested"] !== true ? approval : null;
}

function approvalFromResponse(value: unknown): PendingApproval {
  if (!value || typeof value !== "object")
    throw new Error("The runtime returned an unreadable approval.");
  const row = value as Record<string, unknown>;
  for (const field of [
    "id",
    "run_id",
    "thread_id",
    "tool",
    "call_id",
    "argument_digest",
    "risk",
    "state",
    "created_at",
  ]) {
    if (typeof row[field] !== "string" || !(row[field] as string).trim()) {
      throw new Error(`The runtime did not report the approval's ${field}.`);
    }
  }
  for (const field of ["reason", "decision_scope", "expires_at", "decided_at", "actor"]) {
    if (row[field] !== null && typeof row[field] !== "string") {
      throw new Error(`The runtime returned an invalid approval ${field}.`);
    }
  }
  return row as unknown as PendingApproval;
}

export function canDecideApproval(row: PendingApproval): boolean {
  return row.state === "pending";
}

export function canResumeApproval(row: PendingApproval): boolean {
  return row.state === "approved" || row.state === "denied";
}

/** Decide one call. `scope: "session"` also records a session grant. */
export async function decideApproval(
  id: string,
  allow: boolean,
  scope: "once" | "session",
  note?: string,
): Promise<PendingApproval> {
  const response: unknown = await send(`/approvals/${encodeURIComponent(id)}/decision`, "POST", {
    allow,
    note: note?.trim() ? note.trim() : null,
    scope,
  });
  const row = approvalFromResponse(response);
  if (row.id !== id || row.state !== (allow ? "approved" : "denied")) {
    throw new Error("The runtime did not confirm the requested approval decision.");
  }
  if (allow && row.decision_scope !== (scope === "session" ? "session" : null)) {
    throw new Error("The runtime did not confirm the requested approval scope.");
  }
  return row;
}

/** Ask the runtime to continue the run that was waiting on this call. */
export async function resumeApproval(id: string): Promise<{ run_id: string; thread_id: string }> {
  const response: unknown = await send(`/approvals/${encodeURIComponent(id)}/resume`, "POST");
  const message =
    response && typeof response === "object" ? (response as Record<string, unknown>) : null;
  if (
    !message ||
    typeof message["run_id"] !== "string" ||
    !message["run_id"] ||
    typeof message["thread_id"] !== "string" ||
    !message["thread_id"] ||
    message["role"] !== "assistant"
  ) {
    throw new Error("The runtime returned no confirmed approval continuation.");
  }
  const run: unknown = await get(`/runs/${encodeURIComponent(message["run_id"])}`);
  if (
    !run ||
    typeof run !== "object" ||
    (run as Record<string, unknown>)["state"] !== "completed"
  ) {
    throw new Error(
      "Continuation returned, but the runtime did not confirm a completed run. Inspect the run before retrying.",
    );
  }
  return { run_id: message["run_id"], thread_id: message["thread_id"] };
}

export interface ApprovalRevoked {
  id: string;
  revoked: true;
}

export interface ApprovalExpired {
  id: string;
  expired: true;
}

/**
 * A revoke/expire answer is only believed when it names this exact approval and
 * carries the matching flag. A 200 with someone else's id (or no flag) would
 * otherwise let the panel retire the wrong row.
 */
function confirmedApprovalRetirement(
  response: unknown,
  id: string,
  flag: "revoked" | "expired",
): Record<string, unknown> {
  const row =
    response && typeof response === "object" ? (response as Record<string, unknown>) : null;
  if (!row || row["id"] !== id || row[flag] !== true) {
    throw new Error(
      `The runtime did not confirm the approval ${flag === "revoked" ? "revocation" : "expiry"}.`,
    );
  }
  return row;
}

/**
 * Revoke an approved call (`POST /api/approvals/{id}/revoke`).
 *
 * Revocation is for an already-approved call that must not run: the server
 * refuses a pending one (conflict) and requires a 1–1024 byte reason. The
 * reason is trimmed and checked here so an empty one never reaches the route.
 */
export async function revokeApproval(id: string, reason: string): Promise<ApprovalRevoked> {
  const trimmed = reason.trim();
  if (!trimmed) throw new Error("A reason is required to revoke an approval.");
  confirmedApprovalRetirement(
    await send(`/approvals/${encodeURIComponent(id)}/revoke`, "POST", { reason: trimmed }),
    id,
    "revoked",
  );
  return { id, revoked: true };
}

/**
 * Expire a pending or approved call (`POST /api/approvals/{id}/expire`).
 *
 * The server only expires a call whose recorded expiry has passed; an early
 * request is a 409 whose text is surfaced by the caller, never a silent no-op.
 */
export async function expireApproval(id: string): Promise<ApprovalExpired> {
  confirmedApprovalRetirement(
    await send(`/approvals/${encodeURIComponent(id)}/expire`, "POST"),
    id,
    "expired",
  );
  return { id, expired: true };
}
