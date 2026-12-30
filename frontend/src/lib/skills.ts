import { asList, get, pick, send } from "./http";

export interface Skill {
  name: string;
  description: string;
  enabled: boolean;
  version?: string;
  source?: string;
}

/**
 * Read the catalogue.
 *
 * The rows are the server's: it knows what is installed, what the curator
 * placed where, and how often each skill was used, and it publishes the
 * contract the list renders. The browser does not reshape them.
 */
export async function listSkills(): Promise<Skill[]> {
  const d = await get<{ data?: Skill[] }>("/skills");
  return asList(d, ["skills", "data"]) as unknown as Skill[];
}

export async function setSkillEnabled(name: string, enabled: boolean): Promise<Skill> {
  const d = await send<Record<string, unknown>>(`/skills/${encodeURIComponent(name)}`, "PUT", {
    enabled,
  });
  return d as unknown as Skill;
}

export async function reloadSkills(): Promise<string> {
  const d = await send<Record<string, unknown>>("/skills/reload", "POST", {});
  return String(pick(d, ["message", "status"], "Skills reloaded."));
}

export async function installSkill(name: string): Promise<string> {
  const d = await send<Record<string, unknown>>("/skills/install", "POST", { name });
  return String(pick(d, ["message", "status"], "Install requested."));
}

export interface SkillProposal {
  id: string;
  name: string;
  description: string;
  status: string;
  reason?: string | undefined;
}

/**
 * The proposals awaiting review.
 *
 * A failed read rejects with the server's reason: `[]` must only ever mean the
 * server answered with no proposals, never that the proposals could not be
 * read. (The route itself is another lane's; this client keeps the failure
 * distinguishable from a measured zero.)
 */
export async function listProposals(): Promise<SkillProposal[]> {
  const d = await get<unknown>("/skills/proposals");
  return asList(d, ["proposals", "data"]).map((p, i) => ({
    id: String(pick(p, ["id", "proposal_id"], `proposal-${i}`)),
    name: String(pick(p, ["name", "skill_name"], "")),
    // proposal_json emits title/rationale/body/state — the old keys left
    // every review row blank and permanently "pending".
    description: String(pick(p, ["description", "reason", "title", "rationale", "body"], "")),
    status: String(pick(p, ["status", "state"], "proposed")),
    reason:
      typeof p["reason"] === "string"
        ? p["reason"]
        : typeof p["rationale"] === "string"
          ? p["rationale"]
          : undefined,
  }));
}

export async function approveProposal(id: string): Promise<void> {
  await send(`/skills/proposals/${encodeURIComponent(id)}/approve`, "POST", {});
}

export async function rejectProposal(id: string): Promise<void> {
  await send(`/skills/proposals/${encodeURIComponent(id)}/reject`, "POST", {});
}
