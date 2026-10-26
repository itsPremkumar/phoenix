/**
 * The Phoenix API client.
 *
 * Two things every call has to get right:
 *
 * 1. **Authentication.** A token may be presented as a bearer header or as a session
 *    cookie. The token is kept in `sessionStorage`, so it lives for the browser session
 *    and not on disk.
 * 2. **Failure is visible.** An error response is turned into a thrown `ApiError` with the
 *    server's message. A silent failure that shows an empty list is worse than an error
 *    that says what went wrong.
 */

const TOKEN_KEY = "phoenix.token";

export class ApiError extends Error {
  readonly status: number;
  constructor(status: number, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

/** The token this browser session presents, if any. */
export function token(): string | null {
  try {
    return window.sessionStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

/** Set or clear the token this browser session presents. */
export function setToken(value: string | null): void {
  try {
    if (value === null) {
      window.sessionStorage.removeItem(TOKEN_KEY);
    } else {
      window.sessionStorage.setItem(TOKEN_KEY, value);
    }
  } catch {
    // A browser that refuses storage still works with a cookie session.
  }
}

/** The headers every request carries. */
function headers(extra?: Record<string, string>): Record<string, string> {
  const result: Record<string, string> = { Accept: "application/json", ...extra };
  const current = token();
  if (current) {
    result.Authorization = `Bearer ${current}`;
  }
  return result;
}

/** One API call. */
export async function api<T = unknown>(
  path: string,
  init?: RequestInit & { json?: unknown },
): Promise<T> {
  const { json, ...rest } = init ?? {};
  const response = await fetch(path, {
    ...rest,
    headers: headers(
      json !== undefined
        ? { "Content-Type": "application/json" }
        : (rest.headers as Record<string, string> | undefined),
    ),
    body: json !== undefined ? JSON.stringify(json) : rest.body,
  });
  if (!response.ok) {
    const text = await response.text().catch(() => "");
    let message = text || response.statusText;
    try {
      const parsed = JSON.parse(text) as { error?: string };
      if (parsed.error) {
        message = parsed.error;
      }
    } catch {
      // The body was not JSON; the raw text is the message.
    }
    throw new ApiError(response.status, message);
  }
  if (response.status === 204) {
    return undefined as T;
  }
  const text = await response.text();
  if (!text) {
    return undefined as T;
  }
  try {
    return JSON.parse(text) as T;
  } catch {
    return text as unknown as T;
  }
}

/** A thread in the session list. */
export interface Thread {
  id: string;
  title: string | null;
  workspace: string | null;
  created_at: string;
  updated_at: string;
}

/** A message in a thread. */
export interface Message {
  id: string;
  thread_id: string;
  role: string;
  parts: string;
  tool_calls: string | null;
  created_at: string;
  run_id: string | null;
}

/** The server's health. */
export interface Health {
  status: string;
  database?: string;
  [key: string]: unknown;
}

/** A run. */
export interface Run {
  id: string;
  thread_id: string;
  state: string;
  created_at: string;
  [key: string]: unknown;
}

/** A tool in the catalogue. */
export interface Tool {
  name: string;
  description: string;
  risk: string;
  categories?: string[];
}

/** A pending approval. */
export interface Approval {
  id: string;
  run_id: string;
  tool: string;
  reason: string;
  state: string;
  risk?: string;
  created_at?: string;
}

/** A scheduled job. */
export interface Job {
  id: string;
  name: string;
  prompt: string;
  schedule: string;
  state: string;
  next_run_at: string;
  last_run_at: string | null;
  last_status: string | null;
}

/** An evidence-backed candidate in the proactive agenda. */
export interface ProactiveCandidate {
  id: string;
  dedup_key: string;
  source: string;
  source_event_id: string | null;
  title: string;
  summary: string;
  evidence: unknown;
  confidence: number;
  urgency: number;
  impact: number;
  risk: number;
  priority: number;
  rationale: string;
  status: "proposed" | "accepted" | "dismissed" | "snoozed" | "completed" | "expired";
  goal_id: string | null;
  promoted_goal_id: string | null;
  decision_reason: string | null;
  snoozed_until: string | null;
  expires_at: string;
  created_at: string;
  updated_at: string;
  last_seen_at: string;
}

/** One durable proactive-candidate lifecycle event. */
export interface ProactiveCandidateEvent {
  id: string;
  candidate_id: string;
  event_type: string;
  from_status: string | null;
  to_status: string | null;
  details: unknown;
  created_at: string;
}

/** Owner-visible durable receipt for an asynchronously processed signal. */
export interface ProactiveSignalReceipt {
  id: string;
  source: string;
  source_event_id: string;
  status: "queued" | "leased" | "completed" | "dead";
  attempts: number;
  cycle_attempts: number;
  retry_cycles: number;
  available_at: string;
  last_error: string | null;
  created_at: string;
  updated_at: string;
  deduplicated: boolean;
}

export interface ProactiveSignalEvent {
  id: string;
  signal_id: string;
  event_type: string;
  details: unknown;
  created_at: string;
}

export interface ProactiveNotificationPreferences {
  owner_id: string;
  enabled: boolean;
  minimum_priority: number;
  quiet_start: string | null;
  quiet_end: string | null;
  timezone: string;
  updated_at: string;
}

export interface ProactiveNotificationReceipt {
  id: string;
  candidate_id: string;
  state: string;
  channel: string;
  available_at: string;
  delivered_at: string | null;
  last_error: string | null;
  created_at: string;
  updated_at: string;
}

export interface ProactivePlanApproval {
  id: string;
  candidate_id: string;
  goal_id: string;
  plan_digest: string;
  approved_at: string;
}

export interface ProactiveExecutionBudget {
  max_input_tokens: number | null;
  max_output_tokens: number | null;
  max_total_tokens: number | null;
  max_cost_micros: number | null;
  max_steps: number | null;
  max_tool_calls: number | null;
  max_wall_clock_secs: number | null;
}

export interface ProactiveMetrics {
  candidates_total: number;
  candidates_proposed: number;
  candidates_accepted: number;
  candidates_dismissed: number;
  candidates_snoozed: number;
  candidates_completed: number;
  candidates_expired: number;
  signals_queued: number;
  signals_dead: number;
  notifications_delivered: number;
  notifications_suppressed: number;
  candidate_decisions: number;
  feedback_total: number;
  feedback_useful: number;
  feedback_not_useful: number;
  feedback_false_positive: number;
  verified_successes: number;
  acceptance_rate: number;
  dismissal_rate: number;
  completion_rate: number;
}

export interface ProactiveGoalEvent {
  id: string;
  goal_id: string;
  sequence: number;
  kind: string;
  from_state: string | null;
  to_state: string | null;
  detail: unknown;
  created_at: string;
}

export interface ProactiveOutcome {
  id: string;
  candidate_id: string;
  kind: string;
  source: string;
  rating: number | null;
  detail: unknown;
  created_at: string;
}

export interface ProactivePlanApproval {
  id: string;
  candidate_id: string;
  goal_id: string;
  plan_digest: string;
  approved_at: string;
}

/** An archived context window. */
export interface ContextWindow {
  id: string;
  seq: number;
  reason: string;
  message_count: number;
  truncated: boolean;
  original_message_count: number;
  bytes: number;
  prompt: string;
  summary: string;
  created_at: string;
}

/** One message of an archived context window. */
export interface ContextWindowMessage {
  position: number;
  role: string;
  name: string | null;
  content: string;
}

/** A skill in the library. */
export interface Skill {
  name: string;
  description: string;
  path: string;
  sha256: string;
  pinned: boolean;
  agent_created: boolean;
  use_count: number;
  last_used: string | null;
  modified_at: string;
}

/** A memory record. */
export interface Memory {
  id: string;
  kind: string;
  scope: string;
  content: string;
  summary: string | null;
  confidence: number;
  salience: number;
  created_at: string;
}

/** A search result. */
export interface SearchResults {
  hits: Array<{
    message_id: string;
    thread_id: string;
    role: string;
    content: string;
    created_at: string;
    score: number;
    truncated: boolean;
  }>;
  sessions: Array<{
    thread_id: string;
    title: string | null;
    message_count: number;
    last_message_at: string;
    demoted: boolean;
  }>;
  strategy: string;
  scanned: number;
}

/** The learning graph. */
export interface LearningGraph {
  nodes: Array<{
    id: string;
    label: string;
    kind: string;
    category: string;
    use_count: number;
    agent_created: boolean;
  }>;
  edges: Array<{ from: string; to: string; relation: string; weight: number }>;
  stats: Record<string, number>;
}

/** A toolset in the catalogue. */
export interface Toolset {
  name: string;
  description?: string;
  enabled: boolean;
  tools?: string[];
}
