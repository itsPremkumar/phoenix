/**
 * Context-window occupancy: the typed client over `GET /api/ops/context-windows`.
 *
 * The server owns every number here. This module maps the envelope and derives
 * *only* the words that go beside a value — never the value itself. That split
 * is what stops a client from rendering a window it was not given: a model that
 * declares no `context_window` arrives with `declared_input_window: null`, and
 * `modelWindowView` reports that as "not declared" rather than snapping it to a
 * size, because "we do not know the size of the room" and "the room is empty"
 * lead to opposite decisions.
 *
 * Two envelopes are read:
 *
 *   - the Rust host's `GET /ops/context-windows`:
 *     `{data: [{id, provider, context_window, max_output_tokens}]}`. It carries
 *     no reserve, no usable window and no escalation policy, so those fields
 *     stay `null` rather than being derived from the declared number;
 *   - the older policy document (`{reported, reason, models: [...],
 *     escalation_enabled, notes}`), where every derived field is explicit.
 */

import { get } from "./http";

/** Occupancy bands the Gateway derives, weakest first. */
export type ContextPressureBand = "unknown" | "nominal" | "elevated" | "critical" | "over";

export interface ContextWindowRow {
  name: string;
  /** Provider id the model belongs to, when the payload names one. */
  provider: string | null;
  /** Input window in tokens the operator declared, or `null` when undeclared. */
  declaredInputWindow: number | null;
  /** Output cap the payload declared for the model, or `null` when it named none. */
  maxOutputTokens: number | null;
  /** `declared - output_reserve - next_turn_reserve`, or `null`. */
  usableInputWindow: number | null;
  /** Tokens reserved for output and the next turn; `null` when not reported. */
  reservedTokens: number | null;
  /** True when the reserves were clamped to the configured floor; `null` when not evaluated. */
  clamped: boolean | null;
  reason: string;
  escalationCandidate: string | null;
}

export interface ContextWindows {
  /** False when the Gateway has no policy to report at all. */
  reported: boolean;
  reason: string;
  models: ContextWindowRow[] | null;
  /** `null` when no policy section exists — a third state, not "disabled". */
  escalationEnabled: boolean | null;
  notes: string[];
}

function num(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function bool(value: unknown): boolean | null {
  return typeof value === "boolean" ? value : null;
}

function str(value: unknown, fallback: string): string {
  return typeof value === "string" && value.length > 0 ? value : fallback;
}

function row(raw: Record<string, unknown>): ContextWindowRow {
  return {
    // The ops route names the model `id`; the policy document names it `name`.
    name: str(raw.name, "") || str(raw.id, ""),
    provider: str(raw.provider, "") || null,
    // The ops route declares the window as `context_window`.
    declaredInputWindow: num(raw.declared_input_window ?? raw.context_window),
    maxOutputTokens: num(raw.max_output_tokens),
    usableInputWindow: num(raw.usable_input_window),
    // No reserve is a real absence: `0` would claim the whole window is usable.
    reservedTokens: num(raw.reserved_tokens),
    clamped: bool(raw.clamped),
    reason: str(raw.reason, "not_reported"),
    escalationCandidate: typeof raw.escalation_candidate === "string" ? raw.escalation_candidate : null,
  };
}

export function toContextWindows(payload: unknown): ContextWindows {
  const p = (payload ?? {}) as Record<string, unknown>;
  // The Rust host answers GET /ops/context-windows with
  // `{data: [{id, provider, context_window, max_output_tokens}]}`. Those rows
  // carry no reserve, no usable window and no escalation policy, so every
  // field the server did not send stays null instead of being derived.
  const opsRows = Array.isArray(p.data) ? p.data : null;
  if (opsRows !== null) {
    return {
      reported: true,
      reason: "not_reported",
      models: opsRows.map((m) => row((m ?? {}) as Record<string, unknown>)),
      escalationEnabled: bool(p.escalation_enabled),
      notes: Array.isArray(p.notes) ? p.notes.filter((n): n is string => typeof n === "string") : [],
    };
  }
  const rawModels = p.models;
  return {
    reported: p.reported === true,
    reason: str(p.reason, "not_reported"),
    // `null` is "the Gateway sent no list", which is distinct from `[]`.
    models: Array.isArray(rawModels) ? rawModels.map((m) => row((m ?? {}) as Record<string, unknown>)) : null,
    escalationEnabled: bool(p.escalation_enabled),
    notes: Array.isArray(p.notes) ? p.notes.filter((n): n is string => typeof n === "string") : [],
  };
}

export async function fetchContextWindows(): Promise<ContextWindows> {
  const payload = await get<unknown>("/ops/context-windows");
  return toContextWindows(payload);
}

/* ── pure view helpers ─────────────────────────────────────────────────────── */

/** Words for a band. An unrecognised band renders verbatim, never green. */
export function bandLabel(band: string | null | undefined): string {
  switch (band) {
    case "unknown":
      return "not measured";
    case "nominal":
      return "nominal";
    case "elevated":
      return "elevated";
    case "critical":
      return "critical";
    case "over":
      return "over";
    default:
      return "not reported";
  }
}

/**
 * Tone for a band. `unknown` and an unrecognised word are both neutral-grey:
 * a window nobody measured is not a healthy window, and a word from a newer
 * Gateway must not be snapped into a colour this build invented.
 */
export function bandTone(band: string | null | undefined): "green" | "amber" | "red" | "grey" {
  switch (band) {
    case "nominal":
      return "green";
    case "elevated":
      return "amber";
    case "critical":
    case "over":
      return "red";
    default:
      return "grey";
  }
}

export interface ModelWindowView {
  name: string;
  declaredText: string;
  usableText: string;
  reservedText: string;
  escalationText: string;
  tone: "green" | "amber" | "red" | "grey";
  /** True when the reserves were clamped, which the view must disclose. */
  clamped: boolean;
  /** The server's own machine-readable reason, surfaced beside the words. */
  reason: string;
}

/**
 * Build every sentence one row renders. Keeping them here means the list row
 * and its detail line cannot disagree about the same field, and the suite can
 * drive the function that produces each phrase instead of scraping JSX.
 */
export function modelWindowView(r: ContextWindowRow): ModelWindowView {
  const declared = r.declaredInputWindow;
  const reservedText = r.reservedTokens === null ? "not reported" : r.reservedTokens.toLocaleString();
  if (declared === null) {
    return {
      name: r.name,
      declaredText: "not declared",
      usableText: "not derivable",
      reservedText,
      escalationText: "not comparable",
      tone: "grey",
      clamped: false,
      reason: r.reason,
    };
  }
  return {
    name: r.name,
    declaredText: declared.toLocaleString(),
    usableText: r.usableInputWindow === null ? "not reported" : r.usableInputWindow.toLocaleString(),
    reservedText,
    // No larger-window comparison is sent by either envelope today, so a
    // missing candidate is "not reported" - never "none larger declared",
    // which would assert a comparison that never ran.
    escalationText: r.escalationCandidate ?? "not reported",
    // Only an explicit `clamped: false` is a healthy derivation; a reserve the
    // server never evaluated is unknown, not green.
    tone: r.clamped === true ? "amber" : r.clamped === false ? "green" : "grey",
    clamped: r.clamped === true,
    reason: r.reason,
  };
}

/** Headline for the panel, naming how many models declared nothing. */
export function windowSummaryText(windows: ContextWindows): string {
  if (!windows.reported) return "the Gateway reported no context-window policy";
  if (windows.models === null) return "the Gateway sent no model list";
  const total = windows.models.length;
  const undeclared = windows.models.filter((m) => m.declaredInputWindow === null).length;
  if (total === 0) return "this deployment declares no models";
  if (undeclared === 0) return `${total} model${total === 1 ? "" : "s"}, all declaring a context window`;
  return `${total - undeclared} of ${total} models declare a context window`;
}
