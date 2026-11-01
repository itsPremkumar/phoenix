import { get, send, asList, pick, ApiError } from "./http.mjs";
/** A count is a real number or the honest unknown — never a coerced 0. */
function count(value) {
    return typeof value === "number" && Number.isFinite(value) ? value : null;
}
function text(value, fallback = "") {
    return typeof value === "string" ? value : fallback;
}
function toModelUsage(raw) {
    const rec = (raw && typeof raw === "object" ? raw : {});
    return {
        input_tokens: count(rec.input_tokens),
        output_tokens: count(rec.output_tokens),
        total_tokens: count(rec.total_tokens),
        cache_read_tokens: count(rec.cache_read_tokens),
    };
}
function toRun(r) {
    const rawSplit = r.token_usage_by_model;
    const split = rawSplit && typeof rawSplit === "object" && !Array.isArray(rawSplit)
        ? Object.fromEntries(Object.entries(rawSplit).map(([model, usage]) => [model, toModelUsage(usage)]))
        : null;
    return {
        run_id: String(pick(r, ["run_id", "id"], "")),
        thread_id: String(pick(r, ["thread_id"], "")),
        status: String(pick(r, ["status", "state"], "unknown")),
        assistant_id: String(pick(r, ["assistant_id", "assistant"], "")),
        model: String(pick(r, ["model", "model_name"], "—")),
        created_at: String(pick(r, ["created_at"], "")),
        updated_at: String(pick(r, ["updated_at"], "")),
        error: r.error ?? null,
        stop_reason: r.stop_reason ?? null,
        total_input_tokens: count(pick(r, ["total_input_tokens", "tokens_in"], null)),
        total_output_tokens: count(pick(r, ["total_output_tokens", "tokens_out"], null)),
        total_tokens: count(r.total_tokens),
        llm_call_count: count(r.llm_call_count),
        lead_agent_tokens: count(r.lead_agent_tokens),
        subagent_tokens: count(r.subagent_tokens),
        middleware_tokens: count(r.middleware_tokens),
        message_count: count(r.message_count),
        token_usage_by_model: split && Object.keys(split).length > 0 ? split : null,
    };
}
export async function listThreadRuns(threadId) {
    const d = await get(`/threads/${encodeURIComponent(threadId)}/runs`);
    return asList(d, ["runs", "data"]).map((r) => toRun(r));
}
export async function fetchRun(_threadId, runId) {
    const d = await get(`/runs/${encodeURIComponent(runId)}`);
    return toRun(d);
}
export async function cancelRun(_threadId, runId) {
    await send(`/runs/${encodeURIComponent(runId)}/cancel`, "POST", {});
}
export async function fetchRunMessages(_threadId, runId) {
    const d = await get(`/runs/${encodeURIComponent(runId)}/messages`);
    return asList(d, ["messages", "data"]);
}
/** Page size for one run-events request. The server accepts 1..1000. */
export const RUN_EVENT_PAGE_LIMIT = 500;
/** Hard cap on one cursor walk, so a huge run cannot pull an unbounded stream. */
export const RUN_EVENT_MAX_EVENTS = 4000;
/** Page cap for the same walk; exceeding either reports `complete: false`. */
export const RUN_EVENT_MAX_PAGES = 8;
function toRunEvent(raw) {
    const rawMetadata = raw.metadata ?? raw.payload;
    const metadata = rawMetadata && typeof rawMetadata === "object" && !Array.isArray(rawMetadata)
        ? rawMetadata
        : {};
    return {
        seq: count(raw.seq),
        event_type: text(raw.event_type, text(raw.kind, "unknown")),
        category: text(raw.category, text(raw.severity, "unknown")),
        // Preserve a reported null payload as null. Falling through on null made
        // JSON.stringify(undefined) return undefined, which the timeline rendered
        // as if it were a string and then crashed while reading `.length`.
        content: raw.content !== undefined ? raw.content : raw.message ?? null,
        metadata,
        created_at: typeof raw.created_at === "string" ? raw.created_at : null,
        task_id: typeof metadata.task_id === "string" && metadata.task_id
            ? metadata.task_id
            : typeof raw.task_id === "string" && raw.task_id
                ? raw.task_id
                : null,
    };
}
/** One page of a run's events. Kept for callers that only need a flat list. */
export async function fetchRunEvents(threadId, runId, query = {}) {
    const page = await fetchRunEventsPage(threadId, runId, query);
    return page.events;
}
/**
 * Walk a run's event stream with the server's `after_seq` cursor.
 *
 * New API responses carry an explicit completion flag and a cursor that advances
 * over scanned events, including events removed by server-side filters. Older
 * array responses remain supported by ending on a short page.
 */
export async function fetchRunEventsPage(threadId, runId, query = {}) {
    const limit = Math.min(Math.max(Math.trunc(count(query.limit) ?? RUN_EVENT_PAGE_LIMIT), 1), 1000);
    const maxEvents = Math.max(limit, Math.trunc(count(query.maxEvents) ?? RUN_EVENT_MAX_EVENTS));
    const types = query.eventTypes && query.eventTypes.length > 0 ? [...query.eventTypes] : null;
    const taskId = query.taskId ? String(query.taskId) : null;
    const base = `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/events`;
    const events = [];
    let afterSeq = count(query.afterSeq);
    for (let page = 0; page < RUN_EVENT_MAX_PAGES; page++) {
        const params = [`limit=${limit}`];
        if (types)
            params.push(`event_types=${types.map((t) => encodeURIComponent(t)).join(",")}`);
        if (taskId)
            params.push(`task_id=${encodeURIComponent(taskId)}`);
        if (afterSeq !== null)
            params.push(`after_seq=${afterSeq}`);
        const d = await get(`${base}?${params.join("&")}`);
        const pageData = d && typeof d === "object" && !Array.isArray(d)
            ? d
            : null;
        const rows = asList(d, ["events", "data"]).map((r) => toRunEvent(r));
        events.push(...rows);
        if (pageData?.complete === true)
            return { events, complete: true };
        if (pageData?.complete !== false && rows.length < limit)
            return { events, complete: true };
        const serverCursor = count(pageData?.next_after_seq);
        if (serverCursor !== null) {
            if (afterSeq !== null && serverCursor <= afterSeq)
                return { events, complete: false };
            if (events.length >= maxEvents)
                return { events, complete: false };
            afterSeq = serverCursor;
            continue;
        }
        const lastSeq = rows[rows.length - 1]?.seq ?? null;
        if (lastSeq === null || (afterSeq !== null && lastSeq <= afterSeq))
            return { events, complete: false };
        if (events.length >= maxEvents)
            return { events, complete: false };
        afterSeq = lastSeq;
    }
    return { events, complete: false };
}
// ---------------------------------------------------------------------------
// Severity — the "errors only" filter
// ---------------------------------------------------------------------------
/**
 * Event types the server can narrow to for an errors-only read. These are the
 * only persisted types that carry failure evidence (see the run event stream
 * contract): a root-chain error, an LLM callback error, a terminal subagent
 * status, and the two middleware audits that record a stop.
 */
export const RUN_ISSUE_EVENT_TYPES = [
    "run.error",
    "llm.error",
    "subagent.end",
    "middleware:safety_termination",
    "middleware:loop_detection",
];
/** Terminal subagent statuses that are failures rather than clean finishes. */
export const RUN_FAILED_SUBAGENT_STATUSES = ["failed", "timed_out"];
function eventField(event, field) {
    const content = event.content;
    if (!content || typeof content !== "object" || Array.isArray(content))
        return undefined;
    return content[field];
}
/**
 * Classify one run event for the filter.
 *
 * `error` — root or LLM failure, a failed/timed-out subagent, a hard stop.
 * `warn` — a recorded intervention (safety suppression, loop warning, a
 * cancelled subagent) that is not a failure.
 * `info` — everything else, including a completed subagent.
 */
export function runEventSeverity(event) {
    switch (event.event_type) {
        case "run.error":
        case "llm.error":
            return "error";
        case "subagent.end": {
            const status = eventField(event, "status");
            if (typeof status === "string" && RUN_FAILED_SUBAGENT_STATUSES.includes(status))
                return "error";
            if (status === "cancelled")
                return "warn";
            return "info";
        }
        case "middleware:safety_termination":
            return "warn";
        case "middleware:loop_detection":
            return eventField(event, "action") === "hard_stop" ? "error" : "warn";
        default:
            return "info";
    }
}
/** True when the event is failure evidence (the "errors only" predicate). */
export function isRunIssueEvent(event) {
    return runEventSeverity(event) === "error";
}
/** A bounded, human-readable one-liner for one event row. */
export function summarizeRunEvent(event, maxChars = 240) {
    const raw = event.content;
    let text = "";
    if (typeof raw === "string") {
        text = raw;
    }
    else if (raw && typeof raw === "object" && !Array.isArray(raw)) {
        const rec = raw;
        if (typeof rec.text === "string")
            text = rec.text;
        else if (typeof rec.content === "string")
            text = rec.content;
        else if (typeof rec.error === "string")
            text = rec.error;
        else if (typeof rec.action === "string")
            text = rec.action;
        else if (Array.isArray(rec.tool_calls) && rec.tool_calls.length > 0) {
            const names = rec.tool_calls
                .map((c) => (c && typeof c === "object" ? String(c.name ?? "") : ""))
                .filter(Boolean);
            text = names.length > 0 ? `tool call: ${names.join(", ")}` : "tool call";
        }
        else {
            text = JSON.stringify(rec);
        }
    }
    const oneLine = text.replace(/\s+/g, " ").trim();
    return oneLine.length > maxChars ? `${oneLine.slice(0, maxChars)}…` : oneLine;
}
function toUsageModelRow(raw) {
    const rec = (raw && typeof raw === "object" ? raw : {});
    return {
        model: typeof rec.model === "string" && rec.model ? rec.model : null,
        input_tokens: count(rec.input_tokens),
        output_tokens: count(rec.output_tokens),
        total_tokens: count(rec.total_tokens),
        cache_read_tokens: count(rec.cache_read_tokens),
        cost: count(rec.cost),
    };
}
function toUsageCallRow(raw) {
    const rec = (raw && typeof raw === "object" ? raw : {});
    return {
        seq: count(rec.seq),
        call_index: count(rec.call_index),
        source: rec.source === "subagent" ? "subagent" : "llm_response",
        caller: typeof rec.caller === "string" && rec.caller ? rec.caller : null,
        task_id: typeof rec.task_id === "string" && rec.task_id ? rec.task_id : null,
        model: typeof rec.model === "string" && rec.model ? rec.model : null,
        status: typeof rec.status === "string" && rec.status ? rec.status : null,
        input_tokens: count(rec.input_tokens),
        output_tokens: count(rec.output_tokens),
        total_tokens: count(rec.total_tokens),
        cache_read_tokens: count(rec.cache_read_tokens),
        latency_ms: count(rec.latency_ms),
        cost: count(rec.cost),
        created_at: typeof rec.created_at === "string" && rec.created_at ? rec.created_at : null,
    };
}
/** Per-run, per-model and per-model-call usage with estimated cost. */
export async function fetchRunUsage(threadId, runId) {
    const d = await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/usage`);
    const rec = (d && typeof d === "object" ? d : {});
    const source = rec.by_model_source;
    return {
        run_id: text(rec.run_id),
        thread_id: text(rec.thread_id),
        model: typeof rec.model === "string" && rec.model ? rec.model : null,
        status: text(rec.status, "unknown"),
        total_input_tokens: count(rec.total_input_tokens),
        total_output_tokens: count(rec.total_output_tokens),
        total_tokens: count(rec.total_tokens),
        llm_call_count: count(rec.llm_call_count),
        lead_agent_tokens: count(rec.lead_agent_tokens),
        subagent_tokens: count(rec.subagent_tokens),
        middleware_tokens: count(rec.middleware_tokens),
        by_model: (Array.isArray(rec.by_model) ? rec.by_model : []).map(toUsageModelRow),
        by_model_source: source === "per_model" || source === "run_totals" ? source : "unavailable",
        calls: (Array.isArray(rec.calls) ? rec.calls : []).map(toUsageCallRow),
        calls_complete: rec.calls_complete === true,
        total_cost: count(rec.total_cost),
        currency: typeof rec.currency === "string" && rec.currency ? rec.currency : null,
        pricing_configured: rec.pricing_configured === true,
    };
}
/** `null` means the number is unknown — never rendered as `0`. */
export function formatTokenCount(value) {
    if (value === null)
        return "—";
    if (Math.abs(value) >= 1_000_000)
        return `${(value / 1_000_000).toFixed(2)}M`;
    if (Math.abs(value) >= 1_000)
        return `${(value / 1_000).toFixed(1)}k`;
    return String(value);
}
/**
 * A cost string, or `null` when the server reported no cost. `pricingConfigured`
 * lets the caller say *why* (no pricing configured vs. no price for this model).
 */
export function formatCost(cost, currency) {
    if (cost === null)
        return null;
    if (cost === 0)
        return currency ? `${currency} 0.00` : "0.00";
    if (cost < 0.01)
        return `${currency ? `${currency} ` : ""}${cost.toFixed(6)}`;
    return `${currency ? `${currency} ` : ""}${cost.toFixed(2)}`;
}
export async function fetchWorkspaceChanges(threadId, runId) {
    const d = await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/workspace-changes`);
    return asList(d, ["changes", "files", "data"]).map((c) => ({
        path: String(pick(c, ["path", "file"], "")),
        kind: String(pick(c, ["kind", "change", "status"], "modified")),
        diff: c.diff ?? null,
    }));
}
/**
 * Ask the backend for clean regenerate input for an assistant answer.
 *
 * Returns `null` only when the Gateway has no such route (its 404 carries
 * Starlette's bare `Not Found` detail); every other failure — "only the latest
 * assistant message can be regenerated", "could not find source run", a dead
 * Gateway — is re-raised so the caller can show the reason instead of
 * mistaking a refusal for an unsupported feature and quietly sending a second,
 * duplicate turn.
 */
export async function prepareRegenerate(threadId, messageId) {
    try {
        // Backend requires {message_id} — the target assistant message id.
        return await send(`/threads/${encodeURIComponent(threadId)}/runs/regenerate/prepare`, "POST", { message_id: messageId });
    }
    catch (error) {
        if (isMissingRoute(error))
            return null;
        throw error;
    }
}
/** Ask the backend for edit-replay input. Same failure contract as {@link prepareRegenerate}. */
export async function prepareEditRegenerate(threadId, humanMessageId, replacementText) {
    try {
        // Backend requires {human_message_id, replacement_text}.
        return await send(`/threads/${encodeURIComponent(threadId)}/runs/edit-regenerate/prepare`, "POST", { human_message_id: humanMessageId, replacement_text: replacementText });
    }
    catch (error) {
        if (isMissingRoute(error))
            return null;
        throw error;
    }
}
/** A route-level 404 (`{"detail": "Not Found"}`) means the endpoint is absent; a
 *  404 that names the message or thread is the server answering, not missing. */
function isMissingRoute(error) {
    return (error instanceof ApiError &&
        error.status === 404 &&
        // Starlette's own 404 detail is exactly `Not Found` (the gateway's routes
        // that name a resource instead say e.g. `Message <id> not found`).
        /(?:^|\. )Not Found\s*$/.test(error.message));
}
