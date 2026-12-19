import { get, send, asList, pick } from "./http";
import { asRecord, optBool, optNum } from "./api-envelope";
import { subscribeSseChannel, type SseContract } from "./sse-channel";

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
  /**
   * Active typed records counted by the record store
   * (`count_memory_records_by_kind`). A different measurement from `tiers`:
   * the two count different universes and must never be added together.
   */
  local_items: number | null;
  /**
   * The memory plugin's per-type breakdown. Only types the plugin consults are
   * listed (a disabled or unsupported type is absent, not zero) and legacy
   * rows may be capped - so these counts are not reconcilable with
   * `local_items` and are never summed into one total.
   */
  tiers: MemoryTierCount[];
}

/** What a tier breakdown can honestly say: how many rows were listed and counted. */
export interface TierBreakdownSummary {
  /** Tier rows the plugin listed. */
  listed: number;
  /** Rows that carried a numeric count. */
  counted: number;
  /** Rows without a count - unknown, never zero. */
  uncounted: number;
}

/**
 * Summarize the tier breakdown WITHOUT summing it.
 *
 * The counts are a per-type breakdown of one read, not a second total to
 * compare with `local_items`, so this reports coverage only.
 */
export function summarizeTierBreakdown(tiers: MemoryTierCount[]): TierBreakdownSummary {
  const counted = tiers.filter((tier) => tier.count !== null).length;
  return { listed: tiers.length, counted, uncounted: tiers.length - counted };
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
    .map((row) => ({ tier: text(row["tier"]), count: optNum(row["count"]) }))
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
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    task_id: text(row["task_id"]),
    key: text(row["key"]),
    value: text(row["value"]),
    created_at: asTrimmedText(row["created_at"]),
    expires_at: asTrimmedText(row["expires_at"]),
  };
}

function toEpisodicItem(row: Record<string, unknown>): EpisodicMemoryItem {
  return {
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    content: text(row["content"]),
    outcome: asTrimmedText(row["outcome"]),
    strength: optNum(row["strength"]),
    trace: row["trace"] ?? null,
    sources: row["sources"] ?? null,
    created_at: asTrimmedText(row["created_at"]),
    expires_at: asTrimmedText(row["expires_at"]),
  };
}

function toSemanticNode(row: Record<string, unknown>): SemanticNodeItem {
  return {
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    subject: text(row["subject"]),
    predicate: asTrimmedText(row["predicate"]),
    object: asTrimmedText(row["object"]),
    content: text(row["content"]),
    state: asTrimmedText(row["state"]) ?? "not reported",
    confidence: optNum(row["confidence"]),
    sources: row["sources"] ?? null,
    created_at: asTrimmedText(row["created_at"]),
    updated_at: asTrimmedText(row["updated_at"]),
    superseded_by: asTrimmedText(row["superseded_by"]),
  };
}

function toProceduralSkill(row: Record<string, unknown>): ProceduralSkillItem {
  return {
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    skill_id: text(row["skill_id"]),
    title: text(row["title"]),
    steps: stringList(row["steps"]),
    success_count: optNum(row["success_count"]),
    failure_count: optNum(row["failure_count"]),
    created_at: asTrimmedText(row["created_at"]),
    updated_at: asTrimmedText(row["updated_at"]),
  };
}

function toProspectiveItem(row: Record<string, unknown>): ProspectiveMemoryItem {
  return {
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    intent: text(row["intent"]),
    state: asTrimmedText(row["state"]) ?? "not reported",
    trigger: row["trigger"] ?? null,
    due_at: asTrimmedText(row["due_at"]),
    created_at: asTrimmedText(row["created_at"]),
    completed_at: asTrimmedText(row["completed_at"]),
  };
}

function toCognitiveHit(row: Record<string, unknown>): CognitiveMemoryHit {
  return {
    ...row,
    id: text(row["id"]),
    tier: asTrimmedText(row["tier"]) ?? "not reported",
    content: String(pick(row, ["content", "value", "intent", "title"], "")),
    title: asTrimmedText(row["title"]),
    state: asTrimmedText(row["state"]),
    confidence: optNum(row["confidence"]),
    strength: optNum(row["strength"]),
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
    scope: asTrimmedText(value["scope"]),
    retrieval_enabled: optBool(value["retrieval_enabled"]),
    retrieval_limit: optNum(value["retrieval_limit"]),
    retention_days: optNum(value["retention_days"]),
    local_items: optNum(value["local_items"]),
    tiers: tierList(value["tiers"]),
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
    scope: asTrimmedText(value["scope"]),
    tiers: tierList(value["tiers"]),
  };
}

export async function recallCognitiveMemory(opts: RecallQueryOptions): Promise<RecallResult> {
  const raw = await send<Record<string, unknown>>("/memory/cognitive/recall", "POST", opts);
  const value = asRecord(raw);
  if (!value) throw new Error("Phoenix returned a malformed recall response.");
  return {
    hits: asList(value["hits"], []).map(toCognitiveHit),
    tiers: stringList(value["tiers"]),
    count: optNum(value["count"]),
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
    id: text(row["id"]),
    scope: asTrimmedText(row["scope"]),
    subject: text(row["subject"]),
    predicate: text(row["predicate"]),
    record_a: text(row["record_a"]),
    record_b: text(row["record_b"]),
    detail: text(row["detail"]),
    outcome: text(row["outcome"], "not reported"),
    created_at: asTrimmedText(row["created_at"]),
  }));
}

function toSemanticEdge(row: Record<string, unknown>): SemanticEdgeItem {
  return {
    id: text(row["id"]),
    from_id: text(row["from_id"]),
    to_id: text(row["to_id"]),
    relation: text(row["relation"], "not reported"),
    weight: optNum(row["weight"]),
    metadata: row["metadata"] ?? null,
    valid_from: asTrimmedText(row["valid_from"]),
    valid_to: asTrimmedText(row["valid_to"]),
    created_at: asTrimmedText(row["created_at"]),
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
    scope: asTrimmedText(body["scope"]),
    moved: optNum(body["moved"]),
    facts: stringList(body["facts"]),
  };
}

export async function triggerBeliefReconciliation(): Promise<ReconciliationResult> {
  const body = await send<Record<string, unknown>>("/memory/cognitive/reconcile", "POST", {});
  return {
    scope: asTrimmedText(body["scope"]),
    reconciled_count: optNum(body["reconciled_count"]),
    conflicts_detected_count: optNum(body["conflicts_detected_count"]),
    conflicts_truncated: typeof body["conflicts_truncated"] === "boolean" ? body["conflicts_truncated"] : null,
    details: asList(body, ["details"]).map((row) => ({
      n1: text(row["n1"]),
      n2: text(row["n2"]),
      reason: text(row["reason"]),
      first_id: asTrimmedText(row["first_id"]),
      second_id: asTrimmedText(row["second_id"]),
    })),
    expired_working: optNum(body["expired_working"]),
    cleared_working: optNum(body["cleared_working"]),
    cancelled_intentions: optNum(body["cancelled_intentions"]),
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

/* -------------------------------------------------------------------------- */
/* The canonical agent-memory substrate (Wave 5 panel surface).                */
/* -------------------------------------------------------------------------- */

export interface SubstrateRecord {
  id: string;
  content: string;
  pillar: string;
  category: string;
  state: string;
  confidence: number | null;
  trust: number | null;
  salience: number | null;
  about: string | null;
  source_kind: string | null;
  source_ref: string | null;
  asserted_at: string | null;
  valid_from: string | null;
  valid_until: string | null;
  supersedes: string | null;
  created_at: string | null;
  [key: string]: unknown;
}

export interface SubstrateTrace {
  record_id: string;
  query: string;
  rank: number;
  at: string | null;
  session: string | null;
}

export interface SubstrateAssociation {
  from: string;
  to: string;
  kind: string;
  confidence: number;
  at: string | null;
}

export interface SubstrateDetail {
  record: SubstrateRecord | null;
  recent_traces: SubstrateTrace[];
  associations: SubstrateAssociation[];
  corroboration_count?: number;
}

export interface SubstrateFilters {
  pillar?: string;
  category?: string;
  state?: string;
  about?: string;
  limit?: number;
}

export interface SubstrateRememberInput {
  content: string;
  category?: string;
  pillar?: string;
  about?: string;
  workspace?: string;
  source_kind?: string;
  confidence?: number;
  trust?: number;
  salience?: number;
  trigger_when?: Record<string, unknown>;
}

export interface SubstrateRememberResult {
  record_id: string | null;
  mode: string;
  superseded_record_id: string | null;
  uncertainty_record_id: string | null;
}

export interface SubstrateRecallHit {
  record_id: string;
  text: string;
  score: number;
  pillar: string;
  category: string;
  // RecallHit carries no confidence/trust/about — these stay undefined unless
  // the server actually reports them, so the UI can say "not reported".
  confidence?: number | null;
  trust?: number | null;
  source: string;
  at: string;
  about?: string | null;
}

export interface SubstrateBlackboardEntry {
  id: string;
  topic: string;
  key: string;
  payload: unknown;
  written_by: string;
  created_at: string | null;
  updated_at: string | null;
}

export interface ParametricRegistryItem {
  record_id: string;
  model_id: string;
  model_name: string | null;
  provider: string | null;
  version: string | null;
  base_model: string | null;
  training_method: string | null;
  notes: string | null;
  created_at: string | null;
}

function asNullableText(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value : null;
}

/** Browse canonical `memory_item` rows, optionally filtered by pillar/category. */
export async function fetchSubstrateRecords(filters: SubstrateFilters = {}): Promise<SubstrateRecord[]> {
  const params = new URLSearchParams();
  for (const key of ["pillar", "category", "state", "about"] as const) {
    const value = filters[key];
    if (value) params.set(key, value);
  }
  if (filters.limit) params.set("limit", String(filters.limit));
  const suffix = params.toString() ? `?${params.toString()}` : "";
  const body = await get<Record<string, unknown>>(`/memory/substrate${suffix}`);
  return asList(body, ["records"]).map((row) => ({
    id: asTrimmedText(row["id"]) ?? "",
    content: text(row["content"]),
    pillar: text(row["pillar"]),
    category: text(row["category"]),
    state: text(row["state"]),
    confidence: optNum(row["confidence"]),
    trust: optNum(row["trust"]),
    salience: optNum(row["salience"]),
    about: asNullableText(row["about"]),
    source_kind: asNullableText(row["source_kind"]),
    source_ref: asNullableText(row["source_ref"]),
    asserted_at: asNullableText(row["asserted_at"]),
    valid_from: asNullableText(row["valid_from"]),
    valid_until: asNullableText(row["valid_until"]),
    supersedes: asNullableText(row["supersedes"]),
    created_at: asNullableText(row["created_at"]),
  }));
}

/** Provenance, recall traces and association edges for one canonical record. */
export async function fetchSubstrateDetail(recordId: string): Promise<SubstrateDetail> {
  const body = await get<Record<string, unknown>>(`/memory/substrate/${encodeURIComponent(recordId)}`);
  const raw = body["record"];
  const record = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : null;
  return {
    record: record
      ? {
          id: asTrimmedText(record["id"]) ?? recordId,
          content: text(record["content"]),
          pillar: text(record["pillar"]),
          category: text(record["category"]),
          state: text(record["state"]),
          confidence: optNum(record["confidence"]),
          trust: optNum(record["trust"]),
          salience: optNum(record["salience"]),
          about: asNullableText(record["about"]),
          source_kind: asNullableText(record["source_kind"]),
          source_ref: asNullableText(record["source_ref"]),
          asserted_at: asNullableText(record["asserted_at"]),
          valid_from: asNullableText(record["valid_from"]),
          valid_until: asNullableText(record["valid_until"]),
          supersedes: asNullableText(record["supersedes"]),
          created_at: asNullableText(record["created_at"]),
        }
      : null,
    recent_traces: asList(body, ["recent_traces"]).map((row) => ({
      record_id: text(row["record_id"]),
      query: text(row["query"]),
      rank: optNum(row["rank"]) ?? 0,
      at: asNullableText(row["at"]),
      session: asNullableText(row["session"]),
    })),
    associations: asList(body, ["associations"]).map((row) => ({
      from: text(row["from"]),
      to: text(row["to"]),
      kind: text(row["kind"]),
      confidence: optNum(row["confidence"]) ?? 0,
      at: asNullableText(row["at"]),
    })),
    corroboration_count: optNum(body["corroboration_count"]) ?? 0,
  };
}

/** Write and reconcile a canonical substrate record (`POST /api/memory/substrate/remember`). */
export async function rememberSubstrateRecord(
  input: SubstrateRememberInput,
): Promise<SubstrateRememberResult> {
  const body = await send<Record<string, unknown>>("/memory/substrate/remember", "POST", input);
  const outcome = asRecord(body["outcome"]) ?? {};
  return {
    record_id: asNullableText(body["record_id"]) ?? asNullableText(outcome["new_record_id"]),
    mode: text(outcome["mode"], "committed"),
    superseded_record_id: asNullableText(outcome["superseded_record_id"]),
    uncertainty_record_id: asNullableText(outcome["uncertainty_record_id"]),
  };
}

/** Run strategy-preset hybrid recall against the canonical substrate (`POST /api/memory/substrate/recall`). */
export async function recallSubstrateRecords(opts: {
  query: string;
  strategy?: string;
  category?: string;
  about?: string;
  include_uncertain?: boolean;
  limit?: number;
}): Promise<SubstrateRecallHit[]> {
  const body = await send<Record<string, unknown>>("/memory/substrate/recall", "POST", opts);
  return asList(body, ["hits"]).map((row) => ({
    record_id: text(row["record_id"]),
    text: text(row["text"]),
    score: optNum(row["score"]) ?? 0,
    pillar: text(row["pillar"], "experiential"),
    category: text(row["category"], "knowledge"),
    confidence: optNum(row["confidence"]),
    trust: optNum(row["trust"]),
    source: text(row["source"], "unknown"),
    at: text(row["at"]),
    about: asNullableText(row["about"]),
  }));
}

/** Soft-forget a substrate record (`POST /api/memory/substrate/{recordId}/forget`). */
export async function forgetSubstrateRecord(recordId: string): Promise<boolean> {
  const body = await send<Record<string, unknown>>(
    `/memory/substrate/${encodeURIComponent(recordId)}/forget`,
    "POST",
    {},
  );
  return Boolean(body["forgotten"]);
}

/** Corroborate a substrate record and optionally auto-promote to authoritative (`POST /api/memory/substrate/{recordId}/corroborate`). */
export async function corroborateSubstrateRecord(
  recordId: string,
  byAgent: string,
  promotionThreshold = 3,
): Promise<{ corroboration_count: number; promoted: boolean }> {
  const body = await send<Record<string, unknown>>(
    `/memory/substrate/${encodeURIComponent(recordId)}/corroborate`,
    "POST",
    { by_agent: byAgent, promotion_threshold: promotionThreshold },
  );
  return {
    corroboration_count: optNum(body["corroboration_count"]) ?? 1,
    promoted: Boolean(body["promoted"]),
  };
}

/** Record a procedural execution outcome (`POST /api/memory/substrate/{recordId}/outcome`). */
export async function recordSubstrateOutcome(
  recordId: string,
  succeeded: boolean,
  failureNote?: string,
): Promise<{ confidence: number; failure_lesson_id: string | null }> {
  const body = await send<Record<string, unknown>>(
    `/memory/substrate/${encodeURIComponent(recordId)}/outcome`,
    "POST",
    { succeeded, ...(failureNote ? { failure_note: failureNote } : {}) },
  );
  return {
    confidence: optNum(body["confidence"]) ?? 0.5,
    failure_lesson_id: asNullableText(body["failure_lesson_id"]),
  };
}

/** Read live entries of a substrate blackboard section (`GET /api/memory/substrate/blackboard/{section}`). */
export async function fetchBlackboardSection(section: string): Promise<SubstrateBlackboardEntry[]> {
  const body = await get<Record<string, unknown>>(
    `/memory/substrate/blackboard/${encodeURIComponent(section)}`,
  );
  return asList(body, ["entries"]).map((row) => ({
    id: text(row["id"]),
    topic: text(row["topic"], section),
    key: text(row["key"]),
    payload: row["payload"] ?? null,
    written_by: text(row["written_by"]),
    created_at: asNullableText(row["created_at"]),
    updated_at: asNullableText(row["updated_at"]),
  }));
}

/** Post a keyed JSON object into a substrate blackboard section (`POST /api/memory/substrate/blackboard/{section}`). */
export async function postBlackboardEntry(
  section: string,
  key: string,
  payload: Record<string, unknown>,
  byAgent = "ui",
): Promise<string> {
  const body = await send<Record<string, unknown>>(
    `/memory/substrate/blackboard/${encodeURIComponent(section)}`,
    "POST",
    { key, payload, by_agent: byAgent },
  );
  return text(body["entry_id"]);
}

/** Audit-safely tombstone-clear a substrate blackboard section (`DELETE /api/memory/substrate/blackboard/{section}`). */
export async function clearBlackboardSection(section: string): Promise<number> {
  const body = await send<Record<string, unknown>>(
    `/memory/substrate/blackboard/${encodeURIComponent(section)}`,
    "DELETE",
  );
  return optNum(body["cleared_keys"]) ?? 0;
}

/** List due prospective intentions from the substrate (`GET /api/memory/substrate/prospective/due`). */
export async function fetchDueIntentions(): Promise<SubstrateRecord[]> {
  const body = await get<Record<string, unknown>>("/memory/substrate/prospective/due");
  return asList(body, ["intentions"]).map((row) => ({
    id: asTrimmedText(row["id"]) ?? "",
    content: text(row["content"]),
    pillar: text(row["pillar"]),
    category: text(row["category"]),
    state: text(row["state"]),
    confidence: optNum(row["confidence"]),
    trust: optNum(row["trust"]),
    salience: optNum(row["salience"]),
    about: asNullableText(row["about"]),
    source_kind: asNullableText(row["source_kind"]),
    source_ref: asNullableText(row["source_ref"]),
    asserted_at: asNullableText(row["asserted_at"]),
    valid_from: asNullableText(row["valid_from"]),
    valid_until: asNullableText(row["valid_until"]),
    supersedes: asNullableText(row["supersedes"]),
    created_at: asNullableText(row["created_at"]),
  }));
}

/** List parametric model/weight provenance rows (`GET /api/memory/substrate/parametric`). */
export async function fetchParametricRegistry(): Promise<ParametricRegistryItem[]> {
  const body = await get<Record<string, unknown>>("/memory/substrate/parametric");
  return asList(body, ["entries"]).map((row) => ({
    record_id: text(row["record_id"]),
    model_id: text(row["model_id"]),
    model_name: asNullableText(row["model_name"]),
    provider: asNullableText(row["provider"]),
    version: asNullableText(row["version"]),
    base_model: asNullableText(row["base_model"]),
    training_method: asNullableText(row["training_method"]),
    notes: asNullableText(row["notes"]),
    created_at: asNullableText(row["created_at"]),
  }));
}

/** Upsert a parametric model/weight provenance row (`POST /api/memory/substrate/parametric`). */
export async function upsertParametricEntry(input: {
  model_id: string;
  model_name?: string;
  provider?: string;
  version?: string;
  training_method?: string;
  notes?: string;
}): Promise<string> {
  const body = await send<Record<string, unknown>>("/memory/substrate/parametric", "POST", input);
  return text(body["record_id"]);
}

export interface LifecyclePassReport {
  dream?: Record<string, unknown>;
  consolidation?: Record<string, unknown>;
  forgetting?: Record<string, unknown>;
  elaborated_records?: number;
  reflection_candidates?: number;
  reflections_committed?: number;
  due_intentions?: number;
  dispatched_intention_ids?: string[];
  open_uncertainties?: number;
  watermark_saved?: boolean;
  [key: string]: unknown;
}

export interface LifecycleWatermark {
  owner: string;
  workspace: string;
  last_pass_at: string;
  passes_completed: number;
  last_dispatched_intentions: string[];
  last_report?: LifecyclePassReport;
  [key: string]: unknown;
}

export interface LifecycleWatermarkResponse {
  owner: string;
  workspace: string;
  watermark: LifecycleWatermark | null;
}

export interface SensoryPromoteInput {
  frame_id: string;
  content?: string;
  importance?: number;
  salience?: number;
  modality?: string;
  summary?: string;
  about?: string;
  workspace?: string;
  [key: string]: unknown;
}

export interface SensoryPromoteResponse {
  record_id?: string;
  frame_id: string;
  modality: string;
  category: string;
  source_kind: string;
  [key: string]: unknown;
}

/**
 * Fetch the latest durable lifecycle watermark
 * (`GET /api/memory/substrate/lifecycle/watermark?workspace=...`).
 *
 * The route scopes the read by the caller's derived owner and an explicit
 * workspace; it reads no `owner` query parameter. The argument is therefore a
 * workspace: sending it as `owner` was silently ignored, and the default
 * workspace's watermark came back labelled with a name that was never queried.
 *
 * A failed read rejects with the route's own reason. `null` means only that the
 * route answered with no body - a 503 must never render as "no watermark yet".
 */
export async function fetchLifecycleWatermark(
  workspace?: string,
): Promise<LifecycleWatermarkResponse | null> {
  const params = new URLSearchParams();
  if (workspace) params.set("workspace", workspace);
  const suffix = params.toString() ? `?${params.toString()}` : "";
  const body = await get<LifecycleWatermarkResponse | null>(
    `/memory/substrate/lifecycle/watermark${suffix}`,
  );
  if (!body || typeof body !== "object") return null;
  return body;
}

/** Promote a sensory frame into an episodic memory record (`POST /api/memory/substrate/sensory/promote`). */
export async function promoteSensoryFrame(
  input: SensoryPromoteInput,
): Promise<SensoryPromoteResponse> {
  const payload = {
    frame_id: input.frame_id,
    modality: input.modality ?? "text",
    summary: input.summary ?? input.content ?? "",
    content: input.content,
    importance: input.importance,
    salience: input.salience,
    about: input.about,
    workspace: input.workspace,
  };
  return send<SensoryPromoteResponse>(
    "/memory/substrate/sensory/promote",
    "POST",
    payload,
  );
}

/** The server's own account of a failed blackboard stream, kept as a sentence. */
function blackboardErrorMessage(data: unknown): string {
  const payload = data && typeof data === "object" ? (data as Record<string, unknown>) : {};
  const message = typeof payload["message"] === "string" ? payload["message"].trim() : "";
  return message || "the blackboard stream reported an error";
}

/**
 * Stream real-time snapshots and updates of a substrate blackboard section via Server-Sent Events (SSE).
 * Connects to `/api/memory/substrate/blackboard/${encodeURIComponent(section)}/stream?follow=true`.
 * Returns a teardown function that closes the connection.
 */
export function streamBlackboardSection(
  section: string,
  onEntry: (entry: unknown) => void,
  onError?: (err: Event | Error) => void,
): () => void {
  if (typeof EventSource === "undefined") {
    return () => {};
  }
  // `follow=true` is what keeps this a stream: without it the server answers
  // one snapshot, closes, and EventSource reopens the same one-shot request
  // forever. With it, the server keeps sending updates until it closes.
  const url = `/api/memory/substrate/blackboard/${encodeURIComponent(section)}/stream?follow=true`;
  // NativeAuto: EventSource reopens this headerless stream on its own. The
  // previous loop left it open on error too, so no manual backoff or refetch
  // hook is introduced here.
  const contract: SseContract = {
    name: "substrate-blackboard",
    url,
    policy: "NativeAuto",
    events: ["blackboard_snapshot", "blackboard_update", "error", "message"],
    description: "Headerless live blackboard snapshots and updates.",
  };

  const handleMessage = (data: unknown) => {
    if (Array.isArray((data as { entries?: unknown } | null)?.entries)) {
      for (const entry of (data as { entries: unknown[] }).entries) {
        onEntry(entry);
      }
    } else {
      onEntry(data);
    }
  };

  return subscribeSseChannel({
    url: contract.url,
    events: contract.events,
    policy: contract.policy,
    contract,
    onEvent: (type, data) => {
      // A failed blackboard read arrives as a named `error` frame and the
      // server then closes the stream. Ignoring it dropped the only account of
      // why the stream stopped, and the browser silently reopened it.
      if (type === "error") {
        onError?.(new Error(blackboardErrorMessage(data)));
        return;
      }
      handleMessage(data);
    },
    ...(onError ? { onConnectionError: onError } : {}),
  });
}

export interface LifecycleRunResponse {
  owner: string;
  workspace: string;
  report: LifecyclePassReport;
  watermark: LifecycleWatermark | null;
}

/** Trigger an immediate bounded lifecycle pass for the caller's owner/workspace (`POST /api/memory/substrate/lifecycle/run`). */
export async function triggerSubstrateLifecyclePass(
  workspace?: string,
): Promise<LifecycleRunResponse> {
  return send<LifecycleRunResponse>(
    "/memory/substrate/lifecycle/run",
    "POST",
    workspace ? { workspace } : {},
  );
}

export interface AdaptiveBanditArm {
  strategy: string;
  pulls: number;
  reward_sum: number;
  reward_sq: number;
}

/** Record UCB1 reward feedback for a substrate recall strategy outcome (`POST /api/memory/substrate/recall/feedback`). */
export async function recordSubstrateRecallFeedback(input: {
  strategy: string;
  useful: boolean;
  hit_count?: number;
}): Promise<{ owner: string; arm: AdaptiveBanditArm }> {
  return send<{ owner: string; arm: AdaptiveBanditArm }>(
    "/memory/substrate/recall/feedback",
    "POST",
    input,
  );
}

export interface SubstrateBundle {
  version: number;
  owner: string;
  workspace: string;
  exported_at: string;
  records: SubstrateRecord[];
  associations: SubstrateAssociation[];
  parametric_registry: ParametricRegistryItem[];
  checksum: string;
}

export interface SubstrateImportReport {
  dry_run: boolean;
  committed: number;
  superseded: number;
  uncertain_gated: number;
  skipped: number;
  relations_restored: number;
  parametric_restored: number;
}

/** Export a SHA-256 signed portable substrate bundle (`GET /api/memory/substrate/export`). */
export async function exportSubstrateBundle(opts: {
  workspace?: string;
  limit?: number;
} = {}): Promise<SubstrateBundle> {
  const params = new URLSearchParams();
  if (opts.workspace) params.set("workspace", opts.workspace);
  if (opts.limit) params.set("limit", String(opts.limit));
  const suffix = params.toString() ? `?${params.toString()}` : "";
  return get<SubstrateBundle>(`/memory/substrate/export${suffix}`);
}

/** Import (or dry-run preview) a SHA-256 signed portable substrate bundle (`POST /api/memory/substrate/import`). */
export async function importSubstrateBundle(
  bundle: SubstrateBundle,
  dryRun = false,
): Promise<SubstrateImportReport> {
  return send<SubstrateImportReport>("/memory/substrate/import", "POST", {
    bundle,
    dry_run: dryRun,
  });
}

export interface StrategyBenchmarkEntry {
  strategy: string;
  query: string;
  expected_id: string;
  retrieved_ids: string[];
  hit_at_1: boolean;
  hit_at_k: boolean;
  latency_ms: number;
}

export interface StrategyBenchmarkReport {
  strategies_evaluated: number;
  precision_at_1: number;
  recall_at_k: number;
  latency_p50_ms: number;
  latency_p95_ms: number;
  entries: StrategyBenchmarkEntry[];
}

/** Run the canonical strategy preset benchmark (`POST /api/memory/substrate/benchmark`). */
export async function runSubstrateBenchmark(opts: {
  workspace?: string;
  cleanup?: boolean;
} = {}): Promise<StrategyBenchmarkReport> {
  return send<StrategyBenchmarkReport>("/memory/substrate/benchmark", "POST", {
    workspace: opts.workspace,
    cleanup: opts.cleanup ?? true,
  });
}

