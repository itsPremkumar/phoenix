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

export interface SearchHit {
  message_id: string;
  thread_id: string;
  role: string;
  content: string;
  created_at: string;
  score: number;
  truncated: boolean;
}

export interface SearchSessionRow {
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

export interface LearningNode {
  id: string;
  label: string;
  kind: string;
  category: string;
  use_count: number;
  agent_created: boolean;
}

export interface LearningEdge {
  from: string;
  to: string;
  relation: string;
  weight: number;
}

export interface LearningGraph {
  nodes: LearningNode[];
  edges: LearningEdge[];
  stats: Record<string, number>;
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
  reason: string;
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

/** Decide one call. `scope: "session"` also records a session grant. */
export async function decideApproval(
  id: string,
  allow: boolean,
  scope: "once" | "session",
  note?: string,
): Promise<void> {
  await send(`/approvals/${encodeURIComponent(id)}/decision`, "POST", {
    allow,
    note: note && note.trim() ? note.trim() : null,
    scope,
  });
}

/** Ask the runtime to continue the run that was waiting on this call. */
export async function resumeApproval(id: string): Promise<void> {
  await send(`/approvals/${encodeURIComponent(id)}/resume`, "POST");
}
