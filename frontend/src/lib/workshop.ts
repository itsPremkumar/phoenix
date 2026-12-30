import { text } from "./api-envelope";
import { asList, get, pick, send } from "./http";

// Workshop client: preserved Gateway wire contract, served through the Phoenix relay.
// Rust routes: crates/hosts/phoenix-api/src/routes/skills.rs and routes/parity/tail.rs (/api/skills/workshop).

/** Evidence reference record as normalized by _normalize_evidence ({"ref": ...} plus caller keys). */
interface WorkshopEvidence {
  ref: string;
  [key: string]: unknown;
}

/** Offline evaluation record returned by SkillEvolutionEngine.evaluate (evaluation dict). */
interface WorkshopEvaluation {
  ran_at?: string;
  error?: string | null;
  /** "structural-only" | "structural+subprocess-suite" | null — the validation ACTUALLY performed. */
  validation_kind?: string | null;
  checks_total?: number;
  checks_passed?: number;
  score?: number | null;
  findings?: string[];
  suite?: Record<string, unknown> | null;
  [key: string]: unknown;
}

/** Moderation result recorded alongside an evaluation (status/model/reason). */
interface WorkshopModeration {
  status?: string;
  model?: string | null;
  reason?: string;
  [key: string]: unknown;
}

/** SkillEvolutionProposal.to_dict() — the honest proposal record. */
export interface SkillEvolutionProposal {
  id: string;
  skill_name: string;
  candidate_version: string;
  candidate_md?: string;
  base_version?: string | null;
  status: string;
  evidence: WorkshopEvidence[];
  evaluation?: WorkshopEvaluation | null;
  moderation?: WorkshopModeration | null;
  notes?: string[];
  reject_reason?: string | null;
  created_by?: string;
  created_at?: string;
  updated_at?: string;
  history?: Array<Record<string, unknown>>;
  [key: string]: unknown;
}

function toProposal(raw: Record<string, unknown>): SkillEvolutionProposal {
  const evaluation =
    raw["evaluation"] && typeof raw["evaluation"] === "object"
      ? (raw["evaluation"] as WorkshopEvaluation)
      : null;
  const moderation =
    raw["moderation"] && typeof raw["moderation"] === "object"
      ? (raw["moderation"] as WorkshopModeration)
      : null;
  return {
    ...raw,
    id: String(pick(raw, ["id", "proposal_id"], "")),
    skill_name: String(pick(raw, ["skill_name", "name"], "")),
    candidate_version: String(pick(raw, ["candidate_version"], "")),
    // The Rust proposal record stores its lifecycle in `state`; the old
    // Gateway mirror spelled the same value `status`.
    status: String(pick(raw, ["status", "state"], "proposed")),
    evidence: asList(raw["evidence"], ["evidence"]).map((e) => ({
      ...e,
      ref: String(pick(e, ["ref"], "")),
    })),
    evaluation,
    moderation,
    notes: asList(raw["notes"], ["notes"]).map((n) => text(pick(n, ["note"], n))),
    history: asList(raw["history"], ["history"]),
  } as SkillEvolutionProposal;
}

/** GET /api/skills/workshop/evolution — list proposals (admin-gated by the router). */
export async function listWorkshopProposals(status?: string): Promise<SkillEvolutionProposal[]> {
  const query = status ? `?status=${encodeURIComponent(status)}` : "";
  const d = await get<unknown>(`/skills/workshop/evolution${query}`);
  return asList(d, ["proposals", "data"]).map((raw) => toProposal(raw));
}

/** GET /api/skills/workshop/evolution/{proposal_id} — one proposal record. */
export async function getWorkshopProposal(proposalId: string): Promise<SkillEvolutionProposal> {
  const d = await get<Record<string, unknown>>(
    `/skills/workshop/evolution/${encodeURIComponent(proposalId)}`,
  );
  return toProposal(d ?? {});
}

/**
 * POST /api/skills/workshop/distil — distils the named source skills into a
 * stored proposal and answers `proposal_json` (201).
 *
 * The Rust route reads `sources` (a non-empty string array) and optional
 * `name`/`title`/`body`/`author`; it rejects a request without sources with 400.
 */
export async function distillSkillDraft(input: {
  sources: string[];
  name?: string;
  title?: string;
  body?: string;
  author?: string;
}): Promise<SkillEvolutionProposal> {
  const d = await send<Record<string, unknown>>("/skills/workshop/distil", "POST", input);
  return toProposal(d ?? {});
}

/**
 * POST /api/skills/workshop/publish — stores the authored skill markdown as a
 * review proposal and answers `proposal_json` (201).
 *
 * The Rust route reads `skill_name` (required), `title`, `body` (the authored
 * markdown) and `rationale`; it does not write the active skill.
 */
export async function publishSkillDraft(input: {
  skill_name: string;
  title: string;
  body: string;
  rationale?: string;
  author?: string;
}): Promise<SkillEvolutionProposal> {
  const d = await send<Record<string, unknown>>("/skills/workshop/publish", "POST", input);
  return toProposal(d ?? {});
}

/**
 * POST /api/skills/workshop/evolution — propose a candidate (201, active skill
 * untouched). The Rust route reads `skill_name` and `title` (both required),
 * `body` (the candidate markdown), and optional `kind`/`rationale`/`evidence`/
 * `author`.
 */
export async function proposeSkillEvolution(input: {
  skill_name: string;
  title: string;
  body: string;
  kind?: string;
  rationale?: string;
  evidence?: string[];
  author?: string;
}): Promise<SkillEvolutionProposal> {
  const d = await send<Record<string, unknown>>("/skills/workshop/evolution", "POST", input);
  return toProposal(d ?? {});
}

/** POST /api/skills/workshop/evolution/{id}/evaluate — offline validation + moderation. */
export async function evaluateSkillEvolution(proposalId: string): Promise<SkillEvolutionProposal> {
  const d = await send<Record<string, unknown>>(
    `/skills/workshop/evolution/${encodeURIComponent(proposalId)}/evaluate`,
    "POST",
    {},
  );
  return toProposal(d ?? {});
}

/** POST /api/skills/workshop/evolution/{id}/promote — explicit approve required while auto_promote is off. */
export async function promoteSkillEvolution(
  proposalId: string,
  input: { approve?: boolean; reason?: string } = {},
): Promise<Record<string, unknown>> {
  return send<Record<string, unknown>>(
    `/skills/workshop/evolution/${encodeURIComponent(proposalId)}/promote`,
    "POST",
    { approve: input.approve ?? false, reason: input.reason ?? "" },
  );
}

/** POST /api/skills/workshop/evolution/{id}/rollback — restore the retained pre-promotion body. */
export async function rollbackSkillEvolution(
  proposalId: string,
  reason = "",
): Promise<Record<string, unknown>> {
  return send<Record<string, unknown>>(
    `/skills/workshop/evolution/${encodeURIComponent(proposalId)}/rollback`,
    "POST",
    { reason },
  );
}
