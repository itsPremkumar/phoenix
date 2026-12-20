import { get, send, asList, pick } from "./http";

/**
 * The contract nested under a managed-subagent row.
 *
 * `company_workforce.rs::subagent_json` sends
 * `contract: {objective, role, instructions, timeout_seconds}` beside the
 * flat mirrors. Values the server did not send stay `null` here; they are
 * never defaulted to an empty text or a zero budget.
 */
interface SubagentContract {
  objective: string | null;
  role: string;
  instructions: string | null;
  timeoutSeconds: number | null;
}

/**
 * The liveness verdict a managed-subagent row carries beside its heartbeat.
 *
 * `subagent_json` (company_workforce.rs) derives it from the stored state and
 * `last_heartbeat_at`: an `active`/`running` row is `live`, `stale` or
 * `unknown` depending on its heartbeat, and any other row is `settled` (it is
 * not claiming to run, so liveness is not its question).
 */
export type SubagentLiveness = "live" | "stale" | "unknown" | "settled";

export interface SubagentDef {
  /**
   * The server record id (`msub_…` on the managed-subagent route), or `""`
   * when a legacy definition row carries none.
   *
   * Selection is keyed on this (see `catalogRowKey`), not on `source::name`:
   * two rows can share a name and a source, and that key then selected
   * whichever row came first for every one of them.
   */
  id: string;
  /**
   * True when the row is a managed-subagent record, i.e. it carries the
   * `state`/`contract` fields `subagent_json` always sends.
   *
   * The panel uses it to render the fields this record really has instead of
   * the retired definition fields (tools, skills, system prompt, …), whose
   * absence here is "this route never sends them", not "the server said null".
   */
  managed: boolean;
  name: string;
  /**
   * The server's `display_name`, or `null` when it sent none.
   *
   * `null` is not "unnamed": every catalog row carries a `name`, and the
   * server sends `display_name=None` for builtins that have no separate label.
   * `subagent-catalog-view.ts` owns the fallback sentence so the list and the
   * detail pane cannot disagree about what this row is called.
   */
  displayName: string | null;
  description: string;
  /**
   * The full system prompt, or `null` when the server withheld it.
   *
   * `GET /api/subagents` gates this behind `is_admin_user`
   * (`subagents.py:183`): a non-admin receives `system_prompt=None` for every
   * row. So `null` means "you are not an admin", and rendering it as an empty
   * prompt would claim a definition has no instructions when it plainly does.
   * The reason is disclosed rather than guessed — `promptDisclosure()` names
   * the admin gate as the reading, because it is the one this route can
   * produce.
   */
  systemPrompt: string | null;
  /**
   * The tool allowlist, or `null` when the server did not report one.
   *
   * `null` and `[]` are opposite facts. `SubagentResponse.tools` is
   * `list[str] | None`, so a definition with no `tools` constraint is `null`
   * (unrestricted) while an explicit empty list is `[]` (nothing callable).
   * `pick` already distinguishes them — it returns a real `[]` and falls back
   * only on `undefined`/`null` — so this mapping preserves the distinction and
   * `asStringList` must not collapse it.
   */
  tools: string[] | null;
  /** The deny-list, `null` for unreported. Same `null` vs `[]` distinction. */
  disallowedTools: string[] | null;
  /** Skills this subagent was granted, `null` for unreported. */
  skills: string[] | null;
  model: string;
  /** Turn ceiling, or `null` when unreported — never defaulted to 50 here. */
  maxTurns: number | null;
  /** Wall-clock ceiling in seconds, or `null` when unreported. */
  timeoutSeconds: number | null;
  /**
   * The server's `enabled` flag, or `null` when the server did not send one.
   *
   * It used to be `Boolean(pick(s, ["enabled"], true))` — absent became
   * **enabled**, and `SubagentsSection` painted that as a GREEN "on" badge. A
   * catalog entry the server never enabled was displayed as enabled, with no
   * way to tell the two apart. `SubagentResponse.enabled` is a plain
   * `bool = True` server-side, so a genuine absence is a shape drift or an
   * older Gateway, and it must read as unknown rather than as on.
   */
  enabled: boolean | null;
  source: string;
  editable: boolean;
  /**
   * True when this name is also claimed by a built-in or a `config.yaml`
   * entry. The server keeps all three rows rather than silently shadowing, so
   * two definitions can share a name — and without this flag the UI would
   * present an overridden definition as the only one.
   */
  conflict: boolean;
  /**
   * The `config.yaml -> subagents.agents.<name>` keys explicitly set for this
   * entry, or `null` when the server sent no block. Only fields the operator
   * actually wrote appear here (`_explicit_overrides` reads
   * `model_fields_set`), so an empty object means "nothing was overridden",
   * not "nothing is configured" — the defaults still apply.
   */
  configOverrides: Record<string, unknown> | null;
  /** The row's role, from the contract when present. */
  role: string;
  /** The row's objective, or `null` when the server sent none. */
  objective: string | null;
  /** The stored lifecycle state (`active`, `running`, `cancelled`, …), or `""`. */
  state: string;
  /**
   * The status mirror the server derives (`active` is answered as
   * `running`), or `""` when the row carries no status.
   *
   * It can be `stalled`: the server answers that for an `active`/`running` row
   * whose heartbeat is missing or older than its liveness window, because the
   * stored state is history rather than evidence the worker is alive. It is
   * carried verbatim and `subagentStatusTone` already paints it as a warning.
   */
  status: string;
  /**
   * The server's liveness verdict, or `null` when the row sent none.
   *
   * `null` is "not reported", never `live`: a row from an older Gateway that
   * carries no verdict must not be counted as running.
   */
  liveness: SubagentLiveness | null;
  /**
   * Seconds since the row's last heartbeat, or `null` when the server sent no
   * readable age. Kept under the server's own key because it is the same
   * vocabulary the control route's rows and `SubagentsSection` already read.
   */
  heartbeat_age_seconds: number | null;
  /** The bot this helper belongs to, or `null`. */
  botName: string | null;
  /** The parent agent/run id, or `null`. */
  parentAgentId: string | null;
  /** Creation stamp, or `null`. */
  createdAt: string | null;
  /** Last heartbeat stamp, or `null`. */
  lastHeartbeatAt: string | null;
  /** The nested contract, or `null` for a legacy definition row. */
  contract: SubagentContract | null;
}

/**
 * Map one list value without collapsing "reported empty" into "not reported".
 *
 * `pick` returns a real `[]` for an empty array and falls back to `null` for
 * `undefined`/`null`, so the distinction survives the helper — a wrapper that
 * did `Array.isArray(x) ? x : null` would keep it, while
 * `(pick(s, ["tools"], []) as string[])` would erase it. Non-string entries are
 * dropped rather than stringified: `"12"` is not a tool name, and rendering it
 * as one would put an un-callable chip in the tool list.
 */
function asStringList(
  s: Record<string, unknown>,
  key: string,
): string[] | null {
  const v = pick<unknown>(s, [key], null);
  if (!Array.isArray(v)) return null;
  return v.filter((x): x is string => typeof x === "string" && x !== "");
}

/** A count the server sent, or `null` — never a locally-invented default. */
function asNumberOrNull(
  s: Record<string, unknown>,
  key: string,
): number | null {
  const v = pick<unknown>(s, [key], null);
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

/** A non-empty string the server sent, or `null` — never `""` as a fact. */
function asStringOrNull(
  s: Record<string, unknown>,
  key: string,
): string | null {
  const v = pick<unknown>(s, [key], null);
  return typeof v === "string" && v !== "" ? v : null;
}

/** A nested object the server sent, or `null` for anything else. */
function asRecordOrNull(
  s: Record<string, unknown>,
  key: string,
): Record<string, unknown> | null {
  const v = pick<unknown>(s, [key], null);
  return v && typeof v === "object" && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : null;
}

/**
 * The server's liveness word, or `null` when it sent none this build reads.
 *
 * An unrecognised word (a newer Gateway's vocabulary) is not coerced into one
 * of the four known ones and certainly not into `live`.
 */
function asLivenessOrNull(
  s: Record<string, unknown>,
  key: string,
): SubagentLiveness | null {
  const v = pick<unknown>(s, [key], null);
  return v === "live" || v === "stale" || v === "unknown" || v === "settled"
    ? v
    : null;
}

/**
 * The server's heartbeat age in seconds, or `null`.
 *
 * A negative age means the heartbeat stamp is in the future (clock skew), which
 * is not an age that can be rendered honestly; `SubagentsSection` already
 * treats it as unmeasured, and the mapper refuses it for the same reason
 * instead of handing on a number the badge would have to hide.
 */
function asHeartbeatAgeOrNull(s: Record<string, unknown>): number | null {
  const v = pick<unknown>(s, ["heartbeat_age_seconds"], null);
  return typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null;
}

/**
 * The selection key for one catalog row.
 *
 * The record id is the identity the server actually assigns, so it is the key
 * whenever the row has one. `source::name` survives only as a fallback for a
 * legacy definition row without an id; using it for managed rows made two
 * same-named records select each other.
 */
export function catalogRowKey(d: SubagentDef): string {
  return d.id ? `id::${d.id}` : `${d.source}::${d.name}`;
}

/**
 * The catalog, from `GET /api/subagents`.
 *
 * On this host the route is `list_subagents` (company_workforce.rs): it lists
 * `ManagedSubagentRow`s through `subagent_json`, so a row carries
 * `id/subagent_id, name, role, objective, status, parent_agent_id, contract
 * {objective, role, instructions, timeout_seconds}, bot_name, parent_run_id,
 * state, checkpoint, result, last_heartbeat_at, created_at`.
 *
 * The legacy Python-Gateway definition fields (`display_name`, `description`,
 * `system_prompt`, `tools`, …) are still read when present, so an older
 * Gateway keeps working, but they are no longer the only shape this client
 * understands. Mapping them alone left every real row with an empty name-less
 * source, which grouped the whole catalog under "source not reported".
 *
 * Rejects on failure — an unreachable catalog must not read as an empty one.
 */
export async function listSubagentCatalog(): Promise<SubagentDef[]> {
  const d = await get<unknown>("/subagents");
  return asList(d, ["data", "subagents"]).map((s) => {
    const contractRow = asRecordOrNull(s, "contract");
    const contract: SubagentContract | null = contractRow
      ? {
          objective: asStringOrNull(contractRow, "objective"),
          role: String(pick(contractRow, ["role"], "")),
          instructions:
            typeof contractRow["instructions"] === "string"
              ? contractRow["instructions"]
              : null,
          timeoutSeconds: asNumberOrNull(contractRow, "timeout_seconds"),
        }
      : null;
    const id = String(pick(s, ["id", "subagent_id"], ""));
    const state = String(pick(s, ["state"], ""));
    // The managed route has no `source` field of its own: every row it lists
    // came from the managed-subagent repository. `state`/`contract` are the
    // fields `subagent_json` always sends, so their presence identifies the
    // shape without guessing from a name.
    const managed = contract !== null || state !== "";
    const objective =
      asStringOrNull(s, "objective") ?? contract?.objective ?? null;
    const legacyDescription = String(pick(s, ["description"], ""));
    const legacyPrompt =
      typeof pick<unknown>(s, ["system_prompt"], null) === "string"
        ? String(pick(s, ["system_prompt"], ""))
        : null;
    return {
      id,
      managed,
      name: String(pick(s, ["name"], "")),
      displayName: asStringOrNull(s, "display_name"),
      // The row's purpose: the objective the managed row really carries,
      // falling back to the legacy description only when there is none.
      description: objective ?? legacyDescription,
      // A contract that was sent is authoritative: its null instructions mean
      // the server sent no instructions, not that the legacy field applies.
      systemPrompt: contract ? contract.instructions : legacyPrompt,
      tools: asStringList(s, "tools"),
      disallowedTools: asStringList(s, "disallowed_tools"),
      skills: asStringList(s, "skills"),
      // `SubagentResponse.model` defaults to the literal "inherit", so echoing
      // that string is the server's own wording. An absent model is left as the
      // empty string and the view says so, rather than the client inventing
      // "inherit" on the server's behalf.
      model: String(pick(s, ["model"], "")),
      maxTurns: asNumberOrNull(s, "max_turns"),
      timeoutSeconds:
        asNumberOrNull(s, "timeout_seconds") ??
        contract?.timeoutSeconds ??
        null,
      enabled: typeof s["enabled"] === "boolean" ? s["enabled"] : null,
      source: String(pick(s, ["source"], "")) || (managed ? "managed" : ""),
      editable: typeof s["editable"] === "boolean" ? s["editable"] : false,
      conflict: typeof s["conflict"] === "boolean" ? s["conflict"] : false,
      configOverrides: asRecordOrNull(s, "config_overrides"),
      role: String(pick(contractRow ?? s, ["role"], "")),
      objective,
      state,
      status: String(pick(s, ["status"], "")),
      botName: asStringOrNull(s, "bot_name"),
      parentAgentId:
        asStringOrNull(s, "parent_agent_id") ??
        asStringOrNull(s, "parent_run_id") ??
        asStringOrNull(s, "parent"),
      createdAt: asStringOrNull(s, "created_at"),
      lastHeartbeatAt: asStringOrNull(s, "last_heartbeat_at"),
      // Freshness published beside the raw stamp: an absent or unreadable
      // value stays `null` (unknown), never `live`.
      liveness: asLivenessOrNull(s, "liveness"),
      heartbeat_age_seconds: asHeartbeatAgeOrNull(s),
      contract,
    };
  });
}

export interface LiveSubagent {
  id: string;
  // Backend cancel/result routes look up by name, not by the msub_* id.
  name: string;
  role: string;
  objective: string;
  status: string;
  parent: string;
  /**
   * The server's liveness verdict, when the row carried one.
   *
   * Optional on purpose: an older Gateway sends neither this nor the age, and
   * an absent field must stay absent (unknown) rather than be defaulted to
   * `live`. `SubagentsSection` only counts an explicit `live` as running.
   */
  liveness?: SubagentLiveness;
  /**
   * Seconds since the last heartbeat, when the server sent a readable age.
   *
   * Kept under the server's key: `SubagentsSection` reads
   * `heartbeat_age_seconds` from the row, and renaming it here would silently
   * turn every real age into "heartbeat age not reported".
   */
  heartbeat_age_seconds?: number;
}

function toLiveSubagent(s: Record<string, unknown>, i: number): LiveSubagent {
  // `GET /api/subagents/control` returns `SubagentRecord.to_dict()`, and the
  // contract fields are NESTED: the live payload carries
  // `contract: {objective, role, instructions, timeout_seconds, ...}` beside a
  // top-level `status`, `parent_agent_id` and `subagent_id`.
  //
  // This mapper read `objective` and `role` from the TOP level, where they never
  // appear, so both were always the empty string. `SubagentsSection` then
  // rendered its honest fallback — "Objective not reported by the server." — for
  // a record that carried a perfectly good objective. Observed in a rendered
  // screenshot on 2026-10-06: two live rows, both labelled that way, both
  // actually carrying `contract.objective`.
  //
  // The fallback order is `contract` first, then the flat shape. That keeps the
  // panel working against an older Gateway that answered flat, instead of
  // trading one wrong reading for another.
  const contract =
    s["contract"] && typeof s["contract"] === "object" && !Array.isArray(s["contract"])
      ? (s["contract"] as Record<string, unknown>)
      : null;
  const liveness = asLivenessOrNull(s, "liveness");
  const heartbeatAge = asHeartbeatAgeOrNull(s);
  return {
    id: String(pick(s, ["id", "subagent_id"], `subagent-${i}`)),
    name: String(pick(s, ["name"], "")),
    role: String(pick(contract ?? s, ["role"], "")),
    objective: String(pick(contract ?? s, ["objective", "task"], "")),
    status: String(pick(s, ["status", "state"], "unknown")),
    parent: String(pick(s, ["parent_agent_id", "parent"], "")),
    // Only measured fields are added: a row that sent neither keeps the same
    // shape it had before, and a row that sent them carries the server's word.
    ...(liveness !== null ? { liveness } : {}),
    ...(heartbeatAge !== null ? { heartbeat_age_seconds: heartbeatAge } : {}),
  };
}

/**
 * Parse `GET /api/subagents/control` strictly: accepts a bare array or the
 * `{subagents|data: [...]}` envelope, and throws on anything else so callers
 * can distinguish "request failed" from "there are genuinely no subagents".
 */
export function parseLiveSubagents(body: unknown): LiveSubagent[] {
  let list: unknown = body;
  if (!Array.isArray(list)) {
    if (!list || typeof list !== "object") {
      throw new Error("The server returned an unreadable subagent list.");
    }
    const rec = list as Record<string, unknown>;
    const nested = [rec["subagents"], rec["data"]].find((v) => Array.isArray(v));
    if (!nested) {
      throw new Error("The server returned an unreadable subagent list.");
    }
    list = nested;
  }
  return (list as unknown[]).map((s, i) =>
    s && typeof s === "object"
      ? toLiveSubagent(s as Record<string, unknown>, i)
      : toLiveSubagent({}, i),
  );
}

/** Strict variant for status surfaces: throws on failure instead of reporting an empty fleet. */
export async function fetchLiveSubagentsStrict(): Promise<LiveSubagent[]> {
  return parseLiveSubagents(await get<unknown>("/subagents/control"));
}

/**
 * Fleet read for the status surfaces. Rejects on failure.
 *
 * Exact route: GET /api/subagents/control (subagent_control.py @router.get("")).
 * A former /subagents/live fallback was unwired on this gateway — the only match
 * would be GET /api/subagents/{name}, a single-bot lookup that cannot serve a
 * registry — so an unreachable gateway really is the remaining failure, and
 * that is precisely why it must REJECT.
 *
 * This caught and returned `[]`. Measured against a down Gateway, `[]` is what
 * `SubagentsSection` then rendered as "Running now (0)" and the `EmptyState`
 * "Nothing running" — the UI asserting that no helper is working, when in fact
 * nothing had been read. The `listSubagents` route is also admin-free and
 * answers for a fleet that may legitimately be empty, so an empty list is a
 * real answer and must be distinguishable from a failed read.
 *
 * Kept as the lenient alias for callers that have their own error surface; new
 * callers should prefer `fetchLiveSubagentsStrict` so the reason survives.
 */
export async function listLiveSubagents(): Promise<LiveSubagent[]> {
  return fetchLiveSubagentsStrict();
}

export async function spawnSubagent(
  objective: string,
  role = "general-purpose",
): Promise<Record<string, unknown>> {
  return send<Record<string, unknown>>("/subagents/control/spawn", "POST", {
    // The backend requires a `name`; derive one from the objective so the
    // UI's single "objective" field can actually spawn a helper.
    name: objective.trim().slice(0, 48) || "ui-helper",
    objective,
    role,
    parent_agent_id: "ui",
  });
}

export async function cancelSubagent(
  id: string,
  reason = "Cancelled from UI",
): Promise<void> {
  await send(`/subagents/control/${encodeURIComponent(id)}/cancel`, "POST", {
    reason,
  });
}

/**
 * The deliverable for one subagent, or `null` when the server says there is
 * none. Rejects on failure.
 *
 * The route answers 200 with `{"status": …, "result": null}` when the subagent
 * has no deliverable yet (subagent_control.py:117-124), and 404 with
 * `Subagent '<id>' not found.` otherwise. Those are different facts, and the
 * old `catch { return null }` collapsed both into `null` — so `SubagentsSection`
 * rendered "No result yet — it may still be working." for a request that never
 * completed, inventing a reason for a read that failed.
 *
 * Callers must render the rejection. `null` now means one thing only: the
 * server answered and reported no result.
 */
export async function subagentResult(
  id: string,
): Promise<Record<string, unknown> | null> {
  const d = await get<Record<string, unknown>>(
    `/subagents/control/${encodeURIComponent(id)}/result`,
  );
  // The route answers either with the deliverable itself, or with
  // `{"status": <enum>, "result": null}` when there is none
  // (subagent_control.py:124). An explicit null `result` is therefore the
  // server's own "no deliverable" answer and nothing else — a payload without
  // that key IS the deliverable and is shown verbatim.
  if (d && typeof d === "object" && "result" in d && d["result"] === null)
    return null;
  return d;
}

/**
 * A subagent status as a badge tone, without ever inventing a state.
 *
 * The row read
 * `s.status === "running" ? "blue" : s.status === "failed" || s.status === "error" ? undefined : "green"`,
 * so EVERY status that was not `running`, `failed` or `error` drew a GREEN
 * badge. Measured with a status from a newer Gateway (`awaiting_approval`) the
 * string was preserved correctly and the tone still came out `green`.
 *
 * That is not hypothetical. `SubagentStatusEnum`
 * (alpha/subagents/lifecycle.py) is `created, initializing, ready, running,
 * waiting, blocked, stalled, completed, failed, recovering, cancelled, expired,
 * archived` — ten of those thirteen rendered green, including `cancelled`,
 * `stalled`, `expired` and `archived`, which are exactly the states an operator
 * needs to notice. Green is a claim that the work succeeded.
 *
 * The rule now: a status this build does not name gets the neutral tone and is
 * flagged as unrecognised, never the success colour.
 */
export function subagentStatusTone(
  status: string,
): "green" | "amber" | "blue" | "red" | undefined {
  if (status === "running") return "blue";
  if (status === "completed") return "green";
  if (["failed", "error", "stalled", "expired"].includes(status)) return "red";
  if (["blocked", "waiting", "cancelled", "archived"].includes(status))
    return "amber";
  if (["created", "initializing", "ready", "recovering"].includes(status))
    return "blue";
  return undefined;
}

/** Every value of the server's `SubagentStatusEnum`, so a new one is visible. */
export const KNOWN_SUBAGENT_STATUSES = [
  "created",
  "initializing",
  "ready",
  "running",
  "waiting",
  "blocked",
  "stalled",
  "completed",
  "failed",
  "recovering",
  "cancelled",
  "expired",
  "archived",
] as const;

/** True when this build names the status; false flags a newer Gateway. */
export function isKnownSubagentStatus(status: string): boolean {
  return (KNOWN_SUBAGENT_STATUSES as readonly string[]).includes(status);
}

/** The same rule for a work batch, whose statuses the Gateway owns separately. */
export function batchStatusTone(
  status: string,
): "green" | "amber" | "blue" | "red" | undefined {
  if (status === "running") return "blue";
  if (["completed", "done", "succeeded", "success"].includes(status))
    return "green";
  if (["failed", "error", "stalled", "expired"].includes(status)) return "red";
  if (["blocked", "cancelled", "partial"].includes(status)) return "amber";
  if (["pending", "queued", "created"].includes(status)) return "blue";
  return undefined;
}

/** The same rule for one item inside a batch. */
export function batchItemStatusTone(
  status: string,
): "green" | "amber" | "blue" | "red" | undefined {
  return batchStatusTone(status);
}
