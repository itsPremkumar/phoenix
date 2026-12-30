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

type ProactiveCandidateStatus =
  "proposed" | "accepted" | "dismissed" | "snoozed" | "completed" | "expired";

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

/** One object answer, or null when the payload is not a record. */
function recordOf(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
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

/**
 * Delete one task from a goal's plan
 * (`DELETE /api/goals/{goal_id}/tasks/{task_id}`).
 *
 * The route removes only the task row: child tasks are detached and the goal
 * itself is untouched. Its normal answer is 204 (no body), so an empty payload
 * is success. If the server echoes an envelope instead, it is only trusted when
 * it agrees: `deleted: false`, an id for a different goal/task, or an
 * unreadable body all reject rather than reporting a deletion that did not
 * happen.
 */
export async function deleteGoalTask(goalId: string, taskId: string): Promise<void> {
  const payload = await send<unknown>(
    `/goals/${encodeURIComponent(goalId)}/tasks/${encodeURIComponent(taskId)}`,
    "DELETE",
  );
  if (payload === null || payload === undefined || payload === "") return;
  const row = recordOf(payload);
  if (row === null) throw new Error("The server returned an unreadable task-delete answer.");
  const envelope = recordOf(row["data"]) ?? row;
  if (envelope["deleted"] === false) throw new Error("The server did not delete the task.");
  const echoedGoal = typeof envelope["goal_id"] === "string" ? envelope["goal_id"] : null;
  const echoedTask = typeof envelope["task_id"] === "string" ? envelope["task_id"] : null;
  if (
    (echoedGoal !== null && echoedGoal !== goalId) ||
    (echoedTask !== null && echoedTask !== taskId)
  ) {
    throw new Error("The server answered for a different task; refresh before retrying.");
  }
  if (envelope["deleted"] !== undefined && envelope["deleted"] !== true) {
    throw new Error("The server did not delete the task.");
  }
}

/** The plan analysis the review step renders verbatim; its shape is the plan's. */
export async function fetchGoalPlanAnalysis(goalId: string): Promise<unknown> {
  const payload = await get<{ workflow?: unknown }>(
    `/goals/${encodeURIComponent(goalId)}/plan/analysis`,
  );
  return payload?.workflow ?? null;
}

// ---------------------------------------------------------------------------
// Proactive Plugin v2 Engine & Superagent Coordinator API (`/plugins/phoenix.proactive.core/v1`)
// ---------------------------------------------------------------------------

export type ProactiveAutonomousMode = "off" | "observe" | "reversible_only" | "full";
export type ProactiveJudgmentMode = "heuristic" | "model_assisted";

/** The AttentionState wire vocabulary declared in phoenix-proactive's attention.rs. */
export const PROACTIVE_ATTENTION_STATES = [
  "engaged",
  "available",
  "away",
  "do_not_disturb",
] as const;

export type ProactiveAttentionState = (typeof PROACTIVE_ATTENTION_STATES)[number];

/** True only for a state the server accepts; an unknown word stays a string. */
export function isProactiveAttentionState(value: string): value is ProactiveAttentionState {
  return (PROACTIVE_ATTENTION_STATES as readonly string[]).includes(value);
}

type ProactiveAdmissionCell = "admit" | "defer" | "drop";

/**
 * One admission rule exactly as `AdmissionRule` serializes (policy.rs): a
 * source is matched by id, and its explicit/inferred strength cells decide
 * admit, defer or drop. `scope` is the rule's optional workspace scope, null
 * when the server sends none; `id` is null only if the row omitted it.
 */
interface ProactiveAdmissionRule {
  id: string | null;
  source_id: string;
  scope: string | null;
  explicit_cell: ProactiveAdmissionCell;
  inferred_cell: ProactiveAdmissionCell;
}

function admissionCell(value: unknown): ProactiveAdmissionCell | null {
  return value === "admit" || value === "defer" || value === "drop" ? value : null;
}

/**
 * Map wire admission rows to the typed rule, never casting: a row without a
 * source id or with a cell the server does not define is not a rule. The full
 * raw config is kept by `normalizeConfig`, so a skipped row still round-trips.
 */
function admissionRules(value: unknown): ProactiveAdmissionRule[] {
  if (!Array.isArray(value)) return [];
  const rules: ProactiveAdmissionRule[] = [];
  for (const entry of value) {
    const row = recordOf(entry);
    if (row === null || typeof row["source_id"] !== "string") continue;
    const explicit = admissionCell(row["explicit_cell"]);
    const inferred = admissionCell(row["inferred_cell"]);
    if (explicit === null || inferred === null) continue;
    rules.push({
      id: typeof row["id"] === "string" ? row["id"] : null,
      source_id: row["source_id"],
      scope: typeof row["scope"] === "string" ? row["scope"] : null,
      explicit_cell: explicit,
      inferred_cell: inferred,
    });
  }
  return rules;
}

export interface ProactiveEngineConfig {
  enabled: boolean;
  judgment_mode: ProactiveJudgmentMode;
  autonomous_mode: ProactiveAutonomousMode;
  max_suggestions_per_hour: number;
  cooldown_minutes: number;
  model_calls_per_tick: number;
  policy_version?: number;
  admission?: ProactiveAdmissionRule[];
  /** Raw backend config preserved so PUT round-trips every required serde field. */
  __raw?: Record<string, unknown>;
}

/**
 * The engine status the plugin reports, named after what it measured.
 *
 * `cards_emitted` and `pending_cards` are different facts: an engine can emit
 * nothing and still hold a backlog in its inbox, so the panel shows both rather
 * than letting "0 emitted" read as "nothing waiting". Only counters the server
 * actually sends are represented here; nothing is filled in with a zero.
 */
export interface ProactiveEngineStatus {
  enabled: boolean;
  kill_switch: boolean;
  /**
   * The server's raw AttentionState word, kept verbatim: `""` when it did not
   * report one, and an unrecognized word is displayed as-is rather than being
   * coerced into a state the server never chose.
   */
  attention_state: string;
  ticks_run: number;
  signals_observed: number;
  cards_emitted: number;
  cards_batched: number;
  briefs_rendered: number;
  anomalies_raised: number;
  trust_changes: number;
  dispatched?: number;
  dispatch_failures?: number;
  shadow_cards?: number;
  pending_cards: number;
}

/** AutonomyLevel serializes with its Rust variant names (mandate.rs). */
type ProactiveAutonomyLevel =
  "L0Observe" | "L1Inform" | "L2Recommend" | "L3Prepare" | "L4BoundedExecute" | "L5WorkflowMandate";

/** One ladder move exactly as `TrustEvent` serializes (trust.rs). */
interface ProactiveTrustEvent {
  kind: string;
  from: ProactiveAutonomyLevel;
  to: ProactiveAutonomyLevel;
  reason: string;
  at: string;
}

/**
 * The trust route's answer (router.rs get_trust): the learned rung per signal
 * kind plus the recorded ladder events. A kind absent from `levels` has no
 * learned level yet; it is not at some assumed rung.
 */
interface ProactiveTrustSnapshot {
  levels: Record<string, ProactiveAutonomyLevel>;
  events: ProactiveTrustEvent[];
}

/**
 * One live insight exactly as `get_insights` serializes it: the route sends
 * id/kind/subject/statement/confidence/support and nothing else.
 */
interface ProactiveInsight {
  id: string;
  kind: string;
  subject: string;
  statement: string;
  confidence: number;
  support: number;
}

type ProactiveSuggestionStatus =
  "pending" | "approved" | "rejected" | "snoozed" | "executed" | "ignored";

/**
 * One inbox card exactly as `SuggestionCard` serializes (inbox.rs): the
 * description says why it was raised, recommended_action what to do about it,
 * and priority is the 0-100 ranking score. Nullable fields are null when the
 * server stores none, never a substituted value.
 */
export interface ProactivePluginCard {
  id: string;
  title: string;
  description: string;
  source_event_id: string;
  recommended_action: string;
  autonomy_level: ProactiveAutonomyLevel;
  confidence: number;
  status: ProactiveSuggestionStatus;
  created_at: string;
  snoozed_until: string | null;
  priority: number;
  score_version: number;
  rationale: string;
  evidence: unknown;
  expires_at: string | null;
  signal_kind: string | null;
  shadow: boolean;
  policy_version: number;
}

export interface SuperagentOverview {
  needs_person: Array<{
    id: string;
    slug: string;
    title: string;
    stage: string;
    domain: string;
    updated_at: string;
  }>;
  active_worker_slots: number;
  active_human_slots: number;
  max_worker_slots: number;
  total_open_tickets: number;
}

const PROACTIVE_PLUGIN_BASE = "/plugins/phoenix.proactive.core/v1";
const SUPERAGENT_PLUGIN_BASE = "/plugins/phoenix.superagent/v1";

type WireEngineStatus = {
  engine?: {
    running?: boolean;
    total_ticks?: number;
    signals_processed?: number;
    suggestions_emitted?: number;
    cards_batched?: number;
    briefs_rendered?: number;
    anomalies_raised?: number;
    trust_changes?: number;
    attention_state?: string;
    dispatched?: number;
    dispatch_failures?: number;
    shadow_cards?: number;
  };
  kill_switch_engaged?: boolean;
  pending_cards?: number;
};

// The plugin returns { engine: EngineStatus, kill_switch_engaged, pending_cards }
// with snake_case counters. Each UI number below is one wire field, renamed
// only where the UI's name is clearer; a field the server does not send is
// absent, never a hardcoded 0. `pending_cards` is the inbox backlog and stays
// separate from `cards_emitted` so the two are read as the different facts
// they are. judgment/autonomous mode live in config, not status.
function normalizeStatus(payload: WireEngineStatus | null): ProactiveEngineStatus | null {
  if (!payload || typeof payload !== "object" || !payload.engine) return null;
  const e = payload.engine;
  return {
    enabled: e.running ?? false,
    kill_switch: payload.kill_switch_engaged ?? false,
    attention_state: e.attention_state ?? "",
    ticks_run: e.total_ticks ?? 0,
    signals_observed: e.signals_processed ?? 0,
    cards_emitted: e.suggestions_emitted ?? 0,
    cards_batched: e.cards_batched ?? 0,
    briefs_rendered: e.briefs_rendered ?? 0,
    anomalies_raised: e.anomalies_raised ?? 0,
    trust_changes: e.trust_changes ?? 0,
    ...(e.dispatched !== undefined ? { dispatched: e.dispatched } : {}),
    ...(e.dispatch_failures !== undefined ? { dispatch_failures: e.dispatch_failures } : {}),
    ...(e.shadow_cards !== undefined ? { shadow_cards: e.shadow_cards } : {}),
    pending_cards: payload.pending_cards ?? 0,
  };
}

export async function fetchProactiveEngineStatus(): Promise<ProactiveEngineStatus | null> {
  return normalizeStatus(await get<WireEngineStatus>(`${PROACTIVE_PLUGIN_BASE}/status`));
}

// Rust ProactiveConfig uses judgment / max_items_per_day / min_gap_minutes /
// model_calls_per_tick_cap; the UI uses older names. Map both directions while
// preserving the full raw object so a PUT never drops required fields.
function normalizeConfig(raw: Record<string, unknown>): ProactiveEngineConfig {
  return {
    enabled: raw["enabled"] === true,
    judgment_mode: (raw["judgment"] ??
      raw["judgment_mode"] ??
      "heuristic") as ProactiveJudgmentMode,
    autonomous_mode: (raw["autonomous_mode"] ?? "off") as ProactiveAutonomousMode,
    max_suggestions_per_hour: Number(
      raw["max_items_per_day"] ?? raw["max_suggestions_per_hour"] ?? 0,
    ),
    cooldown_minutes: Number(raw["min_gap_minutes"] ?? raw["cooldown_minutes"] ?? 0),
    model_calls_per_tick: Number(
      raw["model_calls_per_tick_cap"] ?? raw["model_calls_per_tick"] ?? 0,
    ),
    ...(raw["policy_version"] !== undefined
      ? { policy_version: Number(raw["policy_version"]) }
      : {}),
    ...(Array.isArray(raw["admission"]) ? { admission: admissionRules(raw["admission"]) } : {}),
    __raw: raw,
  };
}

export async function fetchProactiveEngineConfig(): Promise<ProactiveEngineConfig | null> {
  const raw = await get<Record<string, unknown>>(`${PROACTIVE_PLUGIN_BASE}/config`);
  return raw && typeof raw === "object" ? normalizeConfig(raw) : null;
}

export async function updateProactiveEngineConfig(
  config: ProactiveEngineConfig,
): Promise<ProactiveEngineConfig | null> {
  // Reapply UI fields onto the raw config under the backend's key names, then
  // send the full object (the backend requires tick_seconds, brief_times, ...).
  const payload: Record<string, unknown> = {
    ...config.__raw,
    enabled: config.enabled,
    judgment: config.judgment_mode,
    autonomous_mode: config.autonomous_mode,
    max_items_per_day: config.max_suggestions_per_hour,
    min_gap_minutes: config.cooldown_minutes,
    model_calls_per_tick_cap: config.model_calls_per_tick,
  };
  // PUT returns { status: "updated", config: {...} } — unwrap the config or
  // the next save posts the wrapper back and fails.
  const result = await send<{ config?: Record<string, unknown> } & Record<string, unknown>>(
    `${PROACTIVE_PLUGIN_BASE}/config`,
    "PUT",
    payload,
  );
  const raw = (result?.config ?? result) as Record<string, unknown>;
  return raw && typeof raw === "object" ? normalizeConfig(raw) : null;
}

export async function setProactiveKillSwitch(engaged: boolean): Promise<void> {
  await send(`${PROACTIVE_PLUGIN_BASE}/kill-switch`, "POST", { engaged });
}

export async function setProactiveAttention(state: ProactiveAttentionState): Promise<void> {
  // The plugin router registers attention as POST (get/post), not PUT.
  await send(`${PROACTIVE_PLUGIN_BASE}/attention`, "POST", { state });
}

export async function fetchProactiveTrust(): Promise<ProactiveTrustSnapshot> {
  const payload = await get<{
    levels?: Record<string, ProactiveAutonomyLevel>;
    events?: ProactiveTrustEvent[];
  }>(`${PROACTIVE_PLUGIN_BASE}/trust`);
  return {
    levels: payload?.levels ?? {},
    events: Array.isArray(payload?.events) ? payload.events : [],
  };
}

export async function fetchProactiveInsights(): Promise<ProactiveInsight[]> {
  // This route answers {insights, count}, not the {data} envelope `rows` reads.
  const payload = await get<{ insights?: ProactiveInsight[] }>(`${PROACTIVE_PLUGIN_BASE}/insights`);
  return Array.isArray(payload?.insights) ? payload.insights : [];
}

export async function fetchProactivePluginInbox(): Promise<ProactivePluginCard[]> {
  const payload = await get<unknown>(`${PROACTIVE_PLUGIN_BASE}/inbox`);
  return rows<ProactivePluginCard>(payload);
}

/** The SignalKind wire vocabulary declared in phoenix-proactive's signal.rs. */
export const PROACTIVE_SIGNAL_KINDS = [
  "run_failed",
  "run_completed",
  "run_cancelled",
  "stalled_run",
  "approval_waiting",
  "tool_error_spike",
  "budget_exhausted",
  "capability_denied",
  "watch_triggered",
  "disk_pressure",
  "brief_due",
  "automation_failed",
  "custom",
  "deadline_approaching",
  "resource_threshold",
  "anomaly_detected",
  "goal_discrepancy",
  "prediction_ready",
  "security_alert",
  "data_stale",
  "heartbeat_missed",
  "external_webhook",
  "human_response_arrived",
  "card_stale",
  "review_aging",
  "blocked_sla",
  "wip_breach",
  "triage_needed",
] as const;

export type ProactiveSignalKind = (typeof PROACTIVE_SIGNAL_KINDS)[number];

export function isProactiveSignalKind(value: string): value is ProactiveSignalKind {
  return (PROACTIVE_SIGNAL_KINDS as readonly string[]).includes(value);
}

export async function triggerProactiveTick(input: {
  kind: ProactiveSignalKind;
  severity: "info" | "notable" | "urgent";
  summary: string;
  detail: string;
  strength?: "explicit" | "inferred";
  source_id?: string;
}): Promise<unknown> {
  return await send(`${PROACTIVE_PLUGIN_BASE}/tick`, "POST", {
    signals: [
      {
        kind: input.kind,
        severity: input.severity,
        summary: input.summary,
        detail: input.detail,
        // `Signal.occurred_at` is a required field (signal.rs); stamp the real
        // send time instead of letting the whole tick 422.
        occurred_at: new Date().toISOString(),
        signature: `${input.kind}:${input.summary.toLowerCase().slice(0, 32)}`,
        source_id: input.source_id ?? "operator.console",
        strength: input.strength ?? "explicit",
      },
    ],
  });
}

export async function fetchSuperagentOverview(): Promise<SuperagentOverview | null> {
  return await get<SuperagentOverview>(`${SUPERAGENT_PLUGIN_BASE}/overview`);
}
