import { get, send } from "./http";

/**
 * Delegation scenarios and the advisory plan they resolve to.
 *
 * `POST /subagents/plan` is a **stub planner** today: it reads only `count`
 * (1–20, default 3) and answers `{planned, spawned, roles}` with a fixed role
 * list. It ignores the prompt, the delegation switch, every capability flag and
 * the child budget, so this client does not send them and never presents the
 * answer as a resolved delegation. What the route does report is mapped
 * verbatim, and the stub itself is always disclosed as a degradation - a
 * preview can be thin, but it must never look empty as though nothing was
 * planned.
 *
 * Unreported fields stay unreported (`null` / empty), never assumed: `shadow`
 * is read from the route's own `spawned` statement, and `isExecutable` is
 * unknown because `spawned` is not an executability claim.
 */

/** One delegation shape. `requirements` are what must be *measured* true first. */
export type Scenario = {
  id: string;
  title: string;
  summary: string;
  /** The mechanism this shape would use: none | single | fan_out | arena | council | pipeline | async. */
  dispatch: string;
  requirements: string[];
  estimatedChildren: number;
  /** The engine that would carry it out, or `""` for a shape that needs none. */
  engine: string;
};

/**
 * A tri-state capability reading.
 *
 * `null` is **unknown**, not absent - a failed read must not be rendered as
 * "not available". This is the same rule the Arena picker follows for its row
 * gating.
 */
export type Measured = boolean | null;

export type ExecutionPlan = {
  /** The shape to render: `subagents` when a plan was reported, else `direct`. */
  scenario: string;
  dispatch: string;
  /** The route's role list, one sentence. Empty when nothing was planned. */
  reason: string;
  estimatedChildren: number;
  admittedChildren: number;
  /** Higher-priority scenarios that were passed over, each with the reason. */
  considered: Array<{ scenario: string; why: string }>;
  /** Anything that had to be lowered or disclosed, naming its bound. */
  degradations: string[];
  /**
   * Advisory-only. Derived from the route's `spawned` statement (`false` means
   * nothing executed, so the plan is a preview); `null` when it was not sent.
   */
  shadow: Measured;
  /** `null`: the route reports `spawned`, which is not an executability claim. */
  isExecutable: Measured;
  perceivedTier: string | null;
  complexity: number | null;
  /** The roles the route says it would plan, verbatim. */
  roles: string[];
  /** The route's own planned count (the number behind `estimatedChildren`). */
  planned: number;
  /** Whether the route reports it already spawned the plan; `null` if unsent. */
  spawned: Measured;
};

type ScenarioCatalogue = {
  scenarios: Scenario[];
  /** Whether an unresolved plan is advisory by default. Read it; do not assume. */
  shadowDefault: boolean;
};

const _str = (v: unknown, fallback = ""): string => (typeof v === "string" ? v : fallback);
const _num = (v: unknown, fallback = 0): number =>
  typeof v === "number" && Number.isFinite(v) ? v : fallback;

function toScenario(row: unknown): Scenario | null {
  if (!row || typeof row !== "object") return null;
  const r = row as Record<string, unknown>;
  if (typeof r["id"] !== "string" || !r["id"]) return null;
  return {
    id: r["id"],
    title: _str(r["title"], r["id"]),
    summary: _str(r["summary"]),
    dispatch: _str(r["dispatch"], "none"),
    requirements: Array.isArray(r["requirements"])
      ? r["requirements"].filter((x): x is string => typeof x === "string")
      : [],
    estimatedChildren: _num(r["estimated_children"]),
    engine: _str(r["engine"]),
  };
}

/** The route's fixed-planner disclosure: always rendered, never an empty preview. */
export const STUB_PLAN_DISCLOSURE =
  "the plan route ignores the prompt, capabilities and budget; it returns a fixed stub and dispatches nothing";

/**
 * Map the `{planned, spawned, roles}` envelope `POST /subagents/plan` sends.
 *
 * Exported for tests. The route is a stub, so the mapping's job is to be
 * exactly as informative as the answer is - no invented scenario, no empty
 * strip - and to disclose the stub itself in `degradations`.
 */
function toPlan(row: unknown): ExecutionPlan {
  const r = (row && typeof row === "object" ? row : {}) as Record<string, unknown>;
  const planned = Math.max(0, Math.floor(_num(r["planned"])));
  const roles = Array.isArray(r["roles"])
    ? r["roles"].filter((role): role is string => typeof role === "string" && role.trim() !== "")
    : [];
  const spawned: Measured = typeof r["spawned"] === "boolean" ? r["spawned"] : null;
  const hasPlan = planned > 0;
  const roleList = roles.join(", ");
  const degradations = [STUB_PLAN_DISCLOSURE];
  if (roles.length > 0 && roles.length !== planned) {
    degradations.push(
      `the route reports ${roles.length} roles for ${planned} planned subagent${planned === 1 ? "" : "s"}`,
    );
  }
  return {
    scenario: hasPlan ? "subagents" : "direct",
    dispatch: hasPlan ? "subagents" : "none",
    reason: hasPlan ? (roleList ? `roles ${roleList}` : "no roles were reported") : "",
    estimatedChildren: planned,
    admittedChildren: planned,
    considered: [],
    degradations,
    // `spawned:false` is the route saying nothing executed, so the plan is a
    // preview; an unsent field stays unknown rather than defaulting to either.
    shadow: spawned === null ? null : !spawned,
    isExecutable: null,
    perceivedTier: null,
    complexity: null,
    roles,
    planned,
    spawned,
  };
}

export async function getScenarioCatalogue(): Promise<ScenarioCatalogue> {
  const value = (await get<unknown>("/subagents/scenarios")) as Record<string, unknown> | null;
  const rows = value && Array.isArray(value["scenarios"]) ? value["scenarios"] : [];
  return {
    scenarios: rows.map(toScenario).filter((s): s is Scenario => s !== null),
    shadowDefault: value?.["shadow_default"] === true,
  };
}

export type PlanInputs = {
  /**
   * Accepted so existing preview call sites keep compiling, but the route
   * ignores it: it is never sent, and it cannot change the plan.
   */
  prompt?: string;
  /** Ignored by the route (never sent), like `prompt`. */
  delegationEnabled?: boolean;
  /** Ignored by the route (never sent). */
  arena?: Measured;
  /** Ignored by the route (never sent). */
  council?: Measured;
  /** Ignored by the route (never sent). */
  workflow?: Measured;
  /** Ignored by the route (never sent). */
  childBudget?: number | null;
  /** Ignored by the route (never sent). */
  scenario?: string;
  /** The only field the route reads: how many subagents to plan (1–20). */
  count?: number;
};

/**
 * Resolve an advisory plan.
 *
 * Only `count` is sent. The route ignores the prompt, the delegation switch,
 * the capability flags and the budget, so forwarding them would imply an
 * influence the answer does not have.
 */
export async function previewExecutionPlan(inputs: PlanInputs = {}): Promise<ExecutionPlan> {
  const payload: Record<string, unknown> = {};
  if (inputs.count !== undefined) payload["count"] = inputs.count;
  return toPlan(await send<unknown>("/subagents/plan", "POST", payload));
}

/** One-line operator copy for a resolved plan. */
export function planHeadline(plan: ExecutionPlan): string {
  if (plan.scenario === "direct") return "No delegation planned";
  if (plan.scenario === "subagents" && plan.planned > 0) {
    return `Planned: ${plan.planned} subagent${plan.planned === 1 ? "" : "s"}`;
  }
  return `Planned: ${plan.scenario.replace(/_/g, " ")}`;
}

/**
 * Whether a resolved plan is worth showing the operator.
 *
 * Lives here rather than in the component so it can be unit-tested
 * (`tests/unit/subagent-scenarios.test.mjs`).
 *
 * The subtlety this encodes: a plan that resolved to `direct` is **not**
 * automatically silent. When a higher-priority scenario was passed over, that
 * skip is the most useful sentence on screen ("you asked for a tournament, Arena
 * could not be read, so this will run directly"). Gating on `degradations`
 * alone - which is what this did first - hid exactly that case, because a skip
 * lands in `considered` and only an explicit request or a budget cut populates
 * `degradations`.
 */
export function planIsNoteworthy(plan: ExecutionPlan): boolean {
  return plan.scenario !== "direct" || plan.degradations.length > 0 || plan.considered.length > 0;
}
