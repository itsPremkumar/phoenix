import { get, send } from "./http";

/**
 * The proactive-agenda client: the runtime's evidence-backed proposal inbox.
 *
 * Ported from the retired `apps/web` React page so the Next.js app is the only
 * frontend. Every call rejects on failure instead of returning an empty list —
 * "the agenda is empty" and "the agenda could not be read" are different facts,
 * and the section renders them differently.
 *
 * The runtime answers list routes with `{data: [...]}` and single objects with a
 * named key (`{metrics}`, `{preferences}`); the readers below unwrap those and
 * keep absent numbers as `null` rather than 0.
 */

export type ProactiveCandidateStatus =
  | "proposed"
  | "accepted"
  | "dismissed"
  | "snoozed"
  | "completed"
  | "expired";

export type ProactiveCandidateStatusFilter = "all" | ProactiveCandidateStatus;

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
  status: ProactiveCandidateStatus;
  goal_id: string | null;
  promoted_goal_id: string | null;
  decision_reason: string | null;
  snoozed_until: string | null;
  expires_at: string;
  created_at: string;
  updated_at: string;
  last_seen_at: string;
}

export interface ProactiveCandidateEvent {
  id: string;
  candidate_id: string;
  event_type: string;
  from_status: string | null;
  to_status: string | null;
  details: unknown;
  created_at: string;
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

/** One task of the promoted goal's persisted plan, as the review step shows it. */
export interface GoalTaskPreview {
  id: string;
  title: string;
  role: string | null;
  state: string;
  priority: number;
  acceptance: string | null;
}

/** The digest a review produces, plus the budget the plan will run under. */
export interface PlanDigest {
  plan_digest: string;
  budget: ProactiveExecutionBudget | null;
}

/** A list route answers `{data: [...]}`; tolerate a bare array from a proxy. */
function rows<T>(payload: unknown): T[] {
  if (Array.isArray(payload)) return payload as T[];
  const data = (payload as { data?: unknown } | null)?.data;
  return Array.isArray(data) ? (data as T[]) : [];
}

export async function fetchCandidates(
  status: ProactiveCandidateStatusFilter,
  limit = 100,
): Promise<ProactiveCandidate[]> {
  const payload = await get<unknown>(
    `/proactive/candidates?status=${encodeURIComponent(status)}&limit=${limit}`,
  );
  return rows<ProactiveCandidate>(payload);
}

export async function fetchMetrics(): Promise<ProactiveMetrics | null> {
  const payload = await get<{ metrics?: ProactiveMetrics }>("/proactive/metrics");
  return payload?.metrics ?? null;
}

export async function fetchSignals(limit = 100): Promise<ProactiveSignalReceipt[]> {
  const payload = await get<unknown>(`/proactive/signals?status=all&limit=${limit}`);
  return rows<ProactiveSignalReceipt>(payload);
}

export async function retrySignal(id: string): Promise<void> {
  await send(`/proactive/signals/${encodeURIComponent(id)}/retry`, "POST");
}

export async function fetchSignalEvents(id: string): Promise<ProactiveSignalEvent[]> {
  const payload = await get<unknown>(`/proactive/signals/${encodeURIComponent(id)}/events`);
  return rows<ProactiveSignalEvent>(payload);
}

export async function fetchNotificationPreferences(): Promise<ProactiveNotificationPreferences | null> {
  const payload = await get<{ preferences?: ProactiveNotificationPreferences }>(
    "/proactive/notifications/preferences",
  );
  return payload?.preferences ?? null;
}

export async function saveNotificationPreferences(
  preferences: ProactiveNotificationPreferences,
): Promise<ProactiveNotificationPreferences | null> {
  const payload = await send<{ preferences?: ProactiveNotificationPreferences }>(
    "/proactive/notifications/preferences",
    "PUT",
    preferences,
  );
  return payload?.preferences ?? null;
}

export async function fetchNotificationReceipts(): Promise<ProactiveNotificationReceipt[]> {
  const payload = await get<unknown>("/proactive/notifications/receipts");
  return rows<ProactiveNotificationReceipt>(payload);
}

export interface CreateCandidateInput {
  title: string;
  summary: string;
  dedup_key: string;
  source: string;
  evidence: unknown;
  confidence: number;
  urgency: number;
  impact: number;
  risk: number;
}

export async function createCandidate(input: CreateCandidateInput): Promise<void> {
  await send("/proactive/candidates", "POST", input);
}

/** `accept` | `dismiss` | `snooze` | `unsnooze` | `complete`. */
export async function candidateDecision(
  id: string,
  action: "accept" | "dismiss" | "snooze" | "unsnooze" | "complete",
  body: Record<string, unknown> = {},
): Promise<void> {
  await send(`/proactive/candidates/${encodeURIComponent(id)}/${action}`, "POST", body);
}

/** Create the draft goal from an accepted candidate, optionally with a plan. */
export async function promoteCandidate(id: string, generatePlan: boolean): Promise<void> {
  await send(
    `/proactive/candidates/${encodeURIComponent(id)}/promote${generatePlan ? "/plan" : ""}`,
    "POST",
  );
}

export async function digestPlan(id: string, goalId: string): Promise<PlanDigest> {
  const payload = await send<{ plan_digest?: string; budget?: ProactiveExecutionBudget }>(
    `/proactive/candidates/${encodeURIComponent(id)}/plan/digest`,
    "POST",
    { goal_id: goalId },
  );
  return {
    plan_digest: payload?.plan_digest ?? "",
    budget: payload?.budget ?? null,
  };
}

export async function approvePlan(id: string, goalId: string, digest: string): Promise<void> {
  await send(`/proactive/candidates/${encodeURIComponent(id)}/plan/approve`, "POST", {
    goal_id: goalId,
    plan_digest: digest,
  });
}

export async function activatePlan(id: string, goalId: string, digest: string): Promise<void> {
  await send(`/proactive/candidates/${encodeURIComponent(id)}/plan/activate`, "POST", {
    goal_id: goalId,
    plan_digest: digest,
  });
}

export async function fetchCandidateEvents(id: string): Promise<ProactiveCandidateEvent[]> {
  const payload = await get<unknown>(`/proactive/candidates/${encodeURIComponent(id)}/events`);
  return rows<ProactiveCandidateEvent>(payload);
}

export async function fetchCandidateOutcomes(id: string): Promise<ProactiveOutcome[]> {
  const payload = await get<unknown>(`/proactive/candidates/${encodeURIComponent(id)}/outcomes`);
  return rows<ProactiveOutcome>(payload);
}

/** `useful` | `not_useful` | `false_positive`. */
export async function recordOutcome(
  id: string,
  kind: "useful" | "not_useful" | "false_positive",
): Promise<void> {
  await send(`/proactive/candidates/${encodeURIComponent(id)}/outcomes`, "POST", {
    kind,
    detail: { context: "agenda_feedback" },
  });
}

export async function fetchGoalEvents(goalId: string): Promise<ProactiveGoalEvent[]> {
  const payload = await get<unknown>(`/proactive/goals/${encodeURIComponent(goalId)}/events`);
  return rows<ProactiveGoalEvent>(payload);
}

export async function fetchGoalTasks(goalId: string): Promise<GoalTaskPreview[]> {
  const payload = await get<unknown>(`/goals/${encodeURIComponent(goalId)}/tasks`);
  return rows<GoalTaskPreview>(payload);
}

/** The plan analysis the review step renders verbatim; its shape is the plan's. */
export async function fetchGoalPlanAnalysis(goalId: string): Promise<unknown> {
  const payload = await get<{ workflow?: unknown }>(
    `/goals/${encodeURIComponent(goalId)}/plan/analysis`,
  );
  return payload?.workflow ?? null;
}
