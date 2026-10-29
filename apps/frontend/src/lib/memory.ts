import { get, send, asList, pick } from "./http";

/**
 * The memory client for the Phoenix runtime.
 *
 * The runtime's memory routes answer either a `{data: [...]}` list or a small
 * summary object. These mappers keep the server's values verbatim: an absent
 * number is `null` (not 0), an unknown state word is preserved, and a failed
 * route rejects instead of looking like an empty store.
 */

export interface MemoryFact {
  id: string;
  content: string;
  [key: string]: unknown;
}

export interface MemoryData {
  facts: MemoryFact[];
}

export interface MemoryTierCount {
  tier: string;
  count: number | null;
}

export interface MemoryStatus {
  scope: string | null;
  retrieval_enabled: boolean | null;
  retrieval_limit: number | null;
  retention_days: number | null;
  /** Total number of active typed memory records in the selected scope. */
  local_items: number | null;
  tiers: MemoryTierCount[];
}

export type MemoryStatusEnvelope = MemoryStatus;

export interface CognitiveOverview {
  scope: string | null;
  tiers: MemoryTierCount[];
}

export interface WorkingMemoryItem {
  id: string;
  scope: string | null;
  task_id: string;
  key: string;
  value: string;
  created_at: string | null;
  expires_at: string | null;
}

export interface EpisodicMemoryItem {
  id: string;
  scope: string | null;
  content: string;
  outcome: string | null;
  strength: number | null;
  trace: unknown;
  sources: unknown;
  created_at: string | null;
  expires_at: string | null;
}

export interface SemanticNodeItem {
  id: string;
  scope: string | null;
  subject: string;
  predicate: string | null;
  object: string | null;
  content: string;
  state: string;
  confidence: number | null;
  sources: unknown;
  created_at: string | null;
  updated_at: string | null;
  superseded_by: string | null;
}

export interface SemanticGraph {
  /** Semantic rows returned for the requested owner and scope. */
  nodes: SemanticNodeItem[];
  /** Subject-predicate-object assertions derived from the scoped semantic rows. */
  edges: SemanticEdgeItem[];
}

export interface SemanticConflictEvidence {
  id: string;
  scope: string | null;
  subject: string;
  predicate: string;
  record_a: string;
  record_b: string;
  detail: string;
  outcome: string;
  created_at: string | null;
}

export interface SemanticEdgeItem {
  id: string;
  from_id: string;
  to_id: string;
  relation: string;
  weight: number | null;
  metadata: unknown;
  valid_from: string | null;
  valid_to: string | null;
  created_at: string | null;
}

export interface ProceduralSkillItem {
  id: string;
  scope: string | null;
  skill_id: string;
  title: string;
  steps: string[];
  success_count: number | null;
  failure_count: number | null;
  created_at: string | null;
  updated_at: string | null;
}

export interface ProspectiveMemoryItem {
  id: string;
  scope: string | null;
  intent: string;
  /** The server's state word, preserved verbatim (for example `pending` or `completed`). */
  state: string;
  trigger: unknown;
  due_at: string | null;
  created_at: string | null;
  completed_at: string | null;
}

export interface RecallQueryOptions {
  query: string;
  limit?: number;
  tiers?: string[];
}

export interface CognitiveMemoryHit {
  id: string;
  tier: string;
  content: string;
  title: string | null;
  state: string | null;
  confidence: number | null;
  strength: number | null;
  [key: string]: unknown;
}

export interface RecallResult {
  hits: CognitiveMemoryHit[];
  tiers: string[];
  count: number | null;
}

export interface ConsolidationResult {
  scope: string | null;
  moved: number | null;
  facts: string[];
}

export interface ReconciliationResult {
  scope: string | null;
  reconciled_count: number | null;
  conflicts_detected_count: number | null;
  conflicts_truncated: boolean | null;
  details: SemanticConflict[];
  expired_working: number | null;
  cleared_working: number | null;
  cancelled_intentions: number | null;
}

export interface SemanticConflict {
  n1: string;
  n2: string;
  reason: string;
  first_id: string | null;
  second_id: string | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asBool(value: unknown): boolean | null {
  return typeof value === "boolean" ? value : null;
}

function asFiniteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function asTrimmedText(value: unknown): string | null {
  return typeof value === "string" && value.trim() ? value : null;
}

function text(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function stringList(value: unknown): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === "string")
    : [];
}

function tierList(value: unknown): MemoryTierCount[] {
  return asList(value, ["tiers"])
    .map((row) => ({ tier: text(row.tier), count: asFiniteNumber(row.count) }))
    .filter((row) => row.tier.length > 0);
}

function toFact(row: Record<string, unknown>, index: number): MemoryFact {
  return {
    ...row,
    id: String(pick(row, ["id", "fact_id"], `fact-${index}`)),
    content: String(pick(row, ["content", "text", "fact"], "")),
  };
}

function toWorkingItem(row: Record<string, unknown>): WorkingMemoryItem {
  return {
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    task_id: text(row.task_id),
    key: text(row.key),
    value: text(row.value),
    created_at: asTrimmedText(row.created_at),
    expires_at: asTrimmedText(row.expires_at),
  };
}

function toEpisodicItem(row: Record<string, unknown>): EpisodicMemoryItem {
  return {
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    content: text(row.content),
    outcome: asTrimmedText(row.outcome),
    strength: asFiniteNumber(row.strength),
    trace: row.trace ?? null,
    sources: row.sources ?? null,
    created_at: asTrimmedText(row.created_at),
    expires_at: asTrimmedText(row.expires_at),
  };
}

function toSemanticNode(row: Record<string, unknown>): SemanticNodeItem {
  return {
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    subject: text(row.subject),
    predicate: asTrimmedText(row.predicate),
    object: asTrimmedText(row.object),
    content: text(row.content),
    state: asTrimmedText(row.state) ?? "not reported",
    confidence: asFiniteNumber(row.confidence),
    sources: row.sources ?? null,
    created_at: asTrimmedText(row.created_at),
    updated_at: asTrimmedText(row.updated_at),
    superseded_by: asTrimmedText(row.superseded_by),
  };
}

function toProceduralSkill(row: Record<string, unknown>): ProceduralSkillItem {
  return {
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    skill_id: text(row.skill_id),
    title: text(row.title),
    steps: stringList(row.steps),
    success_count: asFiniteNumber(row.success_count),
    failure_count: asFiniteNumber(row.failure_count),
    created_at: asTrimmedText(row.created_at),
    updated_at: asTrimmedText(row.updated_at),
  };
}

function toProspectiveItem(row: Record<string, unknown>): ProspectiveMemoryItem {
  return {
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    intent: text(row.intent),
    state: asTrimmedText(row.state) ?? "not reported",
    trigger: row.trigger ?? null,
    due_at: asTrimmedText(row.due_at),
    created_at: asTrimmedText(row.created_at),
    completed_at: asTrimmedText(row.completed_at),
  };
}

function toCognitiveHit(row: Record<string, unknown>): CognitiveMemoryHit {
  return {
    ...row,
    id: text(row.id),
    tier: asTrimmedText(row.tier) ?? "not reported",
    content: String(pick(row, ["content", "value", "intent", "title"], "")),
    title: asTrimmedText(row.title),
    state: asTrimmedText(row.state),
    confidence: asFiniteNumber(row.confidence),
    strength: asFiniteNumber(row.strength),
  };
}

/**
 * Read the flat memory facts. The runtime serves semantic rows here, so a fact
 * is the semantic row's content; the client does not invent a separate store.
 */
export async function fetchMemory(): Promise<MemoryData> {
  const body = await get<Record<string, unknown>>("/memory/facts");
  return { facts: asList(body, ["data", "facts"]).map(toFact) };
}

export async function reloadMemory(): Promise<MemoryData> {
  await send("/memory/reload", "POST", {});
  return fetchMemory();
}

export async function addFact(content: string): Promise<void> {
  await send("/memory/cognitive/semantic", "POST", { content });
}

export async function deleteFact(factId: string): Promise<void> {
  await send(`/memory/facts/${encodeURIComponent(factId)}`, "DELETE");
}

/** Read the runtime's measured memory settings and tier counts. */
export async function fetchMemoryStatus(): Promise<MemoryStatus> {
  const raw = await get<Record<string, unknown>>("/memory/status");
  const value = asRecord(raw);
  if (!value) throw new Error("Phoenix returned a malformed memory status response.");
  return {
    scope: asTrimmedText(value.scope),
    retrieval_enabled: asBool(value.retrieval_enabled),
    retrieval_limit: asFiniteNumber(value.retrieval_limit),
    retention_days: asFiniteNumber(value.retention_days),
    local_items: asFiniteNumber(value.local_items),
    tiers: tierList(value.tiers),
  };
}

/** Backwards-compatible name for the same measured status read. */
export async function memoryStatus(): Promise<MemoryStatus> {
  return fetchMemoryStatus();
}

export async function fetchCognitiveOverview(): Promise<CognitiveOverview> {
  const raw = await get<Record<string, unknown>>("/memory/cognitive/overview");
  const value = asRecord(raw);
  if (!value) throw new Error("Phoenix returned a malformed cognitive overview response.");
  return {
    scope: asTrimmedText(value.scope),
    tiers: tierList(value.tiers),
  };
}

export async function recallCognitiveMemory(opts: RecallQueryOptions): Promise<RecallResult> {
  const raw = await send<Record<string, unknown>>("/memory/cognitive/recall", "POST", opts);
  const value = asRecord(raw);
  if (!value) throw new Error("Phoenix returned a malformed recall response.");
  return {
    hits: asList(value.hits, []).map(toCognitiveHit),
    tiers: stringList(value.tiers),
    count: asFiniteNumber(value.count),
  };
}

export async function fetchWorkingMemory(): Promise<WorkingMemoryItem[]> {
  const body = await get<Record<string, unknown>>("/memory/cognitive/working");
  return asList(body, ["data"]).map(toWorkingItem);
}

export async function addWorkingMemory(taskId: string, key: string, value: string): Promise<WorkingMemoryItem> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/working", "POST", {
    task_id: taskId,
    key,
    value,
  });
  return toWorkingItem(body);
}

export async function clearWorkingMemory(): Promise<void> {
  await send("/memory/cognitive/working", "DELETE");
}

export async function fetchEpisodicMemory(): Promise<EpisodicMemoryItem[]> {
  const body = await get<Record<string, unknown>>("/memory/cognitive/episodic");
  return asList(body, ["data"]).map(toEpisodicItem);
}

export async function recordEpisodicTrace(content: string, outcome?: string): Promise<EpisodicMemoryItem> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/episodic", "POST", {
    content,
    ...(outcome ? { outcome } : {}),
  });
  return toEpisodicItem(body);
}

export async function fetchSemanticGraph(): Promise<SemanticGraph> {
  const body = await get<Record<string, unknown>>("/memory/cognitive/semantic");
  return {
    nodes: asList(body, ["data"]).map(toSemanticNode),
    // Older runtimes returned only semantic rows; retain that read compatibility.
    edges: asList(body, ["edges"]).map(toSemanticEdge),
  };
}

export async function fetchSemanticConflictEvidence(): Promise<SemanticConflictEvidence[]> {
  const body = await get<Record<string, unknown>>("/memory/cognitive/conflicts");
  return asList(body, ["data"]).map((row) => ({
    id: text(row.id),
    scope: asTrimmedText(row.scope),
    subject: text(row.subject),
    predicate: text(row.predicate),
    record_a: text(row.record_a),
    record_b: text(row.record_b),
    detail: text(row.detail),
    outcome: text(row.outcome, "not reported"),
    created_at: asTrimmedText(row.created_at),
  }));
}

function toSemanticEdge(row: Record<string, unknown>): SemanticEdgeItem {
  return {
    id: text(row.id),
    from_id: text(row.from_id),
    to_id: text(row.to_id),
    relation: text(row.relation, "not reported"),
    weight: asFiniteNumber(row.weight),
    metadata: row.metadata ?? null,
    valid_from: asTrimmedText(row.valid_from),
    valid_to: asTrimmedText(row.valid_to),
    created_at: asTrimmedText(row.created_at),
  };
}

// Default is the neutral unverified baseline (0.5): a belief the caller does not
// score has no evidence behind it yet, so we never seed a plausible-looking
// fabricated confidence (was 0.85) that the UI would render as a measured one.
export async function addSemanticBelief(
  subject: string,
  predicate: string,
  object_val: string,
  confidence = 0.5,
): Promise<SemanticNodeItem> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/semantic", "POST", {
    content: [subject, predicate, object_val].filter(Boolean).join(" "),
    subject,
    predicate,
    object: object_val,
    confidence,
  });
  return toSemanticNode(body);
}

export async function fetchProceduralSkills(): Promise<ProceduralSkillItem[]> {
  const body = await get<Record<string, unknown>>("/memory/cognitive/procedural");
  return asList(body, ["data"]).map(toProceduralSkill);
}

export async function registerProceduralSkill(
  skillId: string,
  title: string,
  steps: string[],
): Promise<ProceduralSkillItem> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/procedural", "POST", {
    skill_id: skillId,
    title,
    steps,
  });
  return toProceduralSkill(body);
}

export async function fetchProspectiveMemory(): Promise<ProspectiveMemoryItem[]> {
  const body = await get<Record<string, unknown>>("/memory/prospective");
  return asList(body, ["data"]).map(toProspectiveItem);
}

export async function transitionProspectiveMemory(
  itemId: string,
  action: "complete" | "cancel",
): Promise<void> {
  await send(`/memory/prospective/${encodeURIComponent(itemId)}/${action}`, "POST", {});
}

export async function triggerConsolidation(): Promise<ConsolidationResult> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/consolidate", "POST", {});
  return {
    scope: asTrimmedText(body.scope),
    moved: asFiniteNumber(body.moved),
    facts: stringList(body.facts),
  };
}

export async function triggerBeliefReconciliation(): Promise<ReconciliationResult> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/reconcile", "POST", {});
  return {
    scope: asTrimmedText(body.scope),
    reconciled_count: asFiniteNumber(body.reconciled_count),
    conflicts_detected_count: asFiniteNumber(body.conflicts_detected_count),
    conflicts_truncated: typeof body.conflicts_truncated === "boolean" ? body.conflicts_truncated : null,
    details: asList(body, ["details"]).map((row) => ({
      n1: text(row.n1),
      n2: text(row.n2),
      reason: text(row.reason),
      first_id: asTrimmedText(row.first_id),
      second_id: asTrimmedText(row.second_id),
    })),
    expired_working: asFiniteNumber(body.expired_working),
    cleared_working: asFiniteNumber(body.cleared_working),
    cancelled_intentions: asFiniteNumber(body.cancelled_intentions),
  };
}

export async function deleteSemanticBelief(nodeId: string): Promise<void> {
  await send(`/memory/cognitive/semantic/${encodeURIComponent(nodeId)}`, "DELETE");
}

export async function deleteProceduralSkill(skillId: string): Promise<void> {
  await send(`/memory/cognitive/procedural/${encodeURIComponent(skillId)}`, "DELETE");
}

export async function deleteEpisodicTrace(traceId: string): Promise<void> {
  await send(`/memory/cognitive/episodic/${encodeURIComponent(traceId)}`, "DELETE");
}
