/**
 * Run inspector client — the typed reads behind one run's full story.
 *
 * The Runs view answers "which runs exist"; this answers "what happened in
 * *this* run". Every field below is mapped from a real Gateway response, and
 * the mapping rules are the repo's own:
 *
 *  - **Absent is `null`, never a coerced `0` / `""` / `false`.** A count the
 *    server did not report renders as unknown, not as zero.
 *  - **Server enum strings are preserved verbatim.** `status` is
 *    `string | null`; an unknown status from a newer Gateway is never snapped
 *    to `success`, and a missing one is never mapped to `running`.
 *  - **A failed read rejects.** Every function here lets the transport's
 *    `ApiError` through with the server's own `detail`, so an empty list can
 *    only ever mean "the server said there is nothing".
 *  - **A bounded walk reports `complete: false`.** A partial transcript, event
 *    stream or history page is never presented as the whole thing.
 *
 * One deliberate non-substitution: the run's **terminal status, error and stop
 * reason come from the run record** (`GET .../runs/{rid}`), never from the
 * `run.end` event's `metadata.status`. A real run in this repository carries
 * `status: "error"` on the record while its own `run.end` event reports
 * `metadata.status: "success"` — the graph finished, the run did not.
 * Substituting one for the other erases exactly the failure a user opens an
 * inspector to find, so the inspector shows the record's status as the terminal
 * status and renders the event's own metadata as itself.
 *
 * Four further facts the Gateway reports that a run record alone cannot answer,
 * each read from the surface that actually carries it and each kept apart from
 * the field it is easy to confuse it with:
 *
 *  - **The serving model is not `run.model`.** `RunResponse.model` is
 *    `RunRecord.model_name`, which `runtime/runs/worker.py` writes from
 *    `LeadAgentAssembly.effective_model` — the *configured* Alpha model name
 *    (`alpha-free`). The model that actually answered is
 *    `response_metadata.model_name` on the run's own `llm.ai.response` rows
 *    (`opencode-zen:space-bunny-free`). `servingModelsFrom` reads that, and the
 *    two are rendered as two separate facts.
 *  - **A tool's `status` is not a verdict.** LangChain defaults
 *    `ToolMessage.status` to `"success"`; on the persisted event feed
 *    `additional_kwargs.alpha_tool_meta` is frequently `{}`, so the only
 *    evidence left for a failed call is the recorded output. The shell's own
 *    trailing exit marker is the evidence the backend itself preserves for
 *    this (`sandbox/tools.py::_BASH_EXIT_MARKER_TAIL_RE`), so it is read here
 *    too — and it is reported as a *conflict with the run's own status*, never
 *    as a verdict the inspector invented.
 *  - **An error code's message describes a family, not this run.** A
 *    `RecursionLimit` is folded into `RUN_QUOTA_EXCEEDED`, whose message is
 *    "A run or token budget for this thread is exhausted" — a claim that did
 *    not happen. `runFailureFrom` therefore reports the code, the registry
 *    message, and the run's own `error_type` side by side.
 *  - **A delegation is recorded on the thread, not on the run.** The
 *    `subagent.*` events ride the parent's stream and are only persisted for a
 *    run whose `stream_mode` includes `custom`, so a real delegation can record
 *    zero of them. `ThreadState.delegations` (read through
 *    `GET /threads/{id}/state`) is where the delegation actually is, and it
 *    carries the `run_id` that made it.
 */
import { get, send } from "./http.mjs";
import { fetchRunEventsPage, runEventSeverity } from "./runs.mjs";
import { honestToolStatus } from "./sse-reducer.mjs";
/* ── strict readers ────────────────────────────────────────────────────────── */
/** A real number, or `null` for anything the server did not measure. */
function count(value) {
    return typeof value === "number" && Number.isFinite(value) ? value : null;
}
/** A non-empty string, or `null`. Never `""` standing in for a field. */
function str(value) {
    return typeof value === "string" && value !== "" ? value : null;
}
/** A present string including the empty one — for free-text bodies. */
function text(value) {
    return typeof value === "string" ? value : null;
}
/** An explicit boolean, or `null` when the server sent no boolean. */
function flag(value) {
    return typeof value === "boolean" ? value : null;
}
function rec(value) {
    return value && typeof value === "object" && !Array.isArray(value) ? value : null;
}
export function toRunVerification(raw) {
    const body = rec(raw) ?? {};
    const report = rec(body.report);
    const criteria = report && Array.isArray(report.criteria)
        ? report.criteria.map((item) => {
            const criterion = rec(item) ?? {};
            return {
                criterion: str(criterion.criterion),
                verdict: str(criterion.verdict),
                evidence: text(criterion.evidence),
                evaluated: flag(criterion.evaluated),
                holds: flag(criterion.holds),
            };
        })
        : null;
    return {
        status: str(body.status),
        reason: text(body.reason),
        evaluator: str(report?.evaluator),
        criteria,
        history: Array.isArray(body.history)
            ? body.history.flatMap((item) => {
                const entry = rec(item);
                return entry ? [{ attemptId: str(entry.attempt_id), measuredAt: str(entry.measured_at), status: str(entry.status), reason: text(entry.reason) }] : [];
            })
            : [],
        historyComplete: flag(body.history_complete),
        historyCount: count(body.history_count),
    };
}
/** `GET /threads/{id}/runs/{rid}/verification` — measured acceptance only. */
export async function fetchRunVerification(threadId, runId) {
    const d = await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/verification`);
    return toRunVerification(d);
}
/** Explicitly measures the run evidence again; each deliberate call is appended to history. */
export async function recheckRunVerification(threadId, runId) {
    const d = await send(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/verification/recheck`, "POST", {});
    return toRunVerification(d);
}
/**
 * Read a message body that may be plain text or a list of content blocks.
 * Anything else is `null` with `readable: false` — never an empty string,
 * which would render as "the user sent nothing".
 */
function messageBody(value) {
    if (typeof value === "string")
        return { text: value, readable: true };
    if (Array.isArray(value)) {
        const parts = [];
        for (const block of value) {
            const body = rec(block);
            if (!body)
                continue;
            const part = text(body.text);
            if (part !== null)
                parts.push(part);
        }
        return { text: parts.join("\n"), readable: true };
    }
    return { text: null, readable: false };
}
function toInputMessages(input) {
    const container = rec(input);
    if (!container)
        return { messages: null, readable: false };
    const raw = container.messages ?? container.input ?? container;
    if (!Array.isArray(raw))
        return { messages: null, readable: false };
    return {
        messages: raw.map((item) => {
            const message = rec(item);
            if (!message)
                return { role: null, text: null };
            return {
                role: str(message.role) ?? str(message.type),
                text: messageBody(message.content ?? message.text).text,
            };
        }),
        readable: true,
    };
}
/** Map one run record from the list, page, or detail route — they agree. */
export function toRunRecord(raw) {
    const r = rec(raw) ?? {};
    const meta = rec(r.metadata);
    const kwargs = rec(r.kwargs);
    const input = toInputMessages(kwargs ? kwargs.input : null);
    const split = rec(r.token_usage_by_model);
    const byModel = split
        ? Object.entries(split).map(([model, usage]) => {
            const u = rec(usage) ?? {};
            return {
                model,
                input: count(u.input_tokens),
                output: count(u.output_tokens),
                total: count(u.total_tokens),
            };
        })
        : null;
    return {
        run_id: str(r.run_id) ?? str(r.id),
        thread_id: str(r.thread_id),
        status: str(r.status),
        error: text(r.error),
        stop_reason: text(r.stop_reason),
        model: str(r.model) ?? str(r.model_name),
        assistant_id: str(r.assistant_id) ?? str(r.assistant),
        multitask_strategy: str(r.multitask_strategy),
        created_at: str(r.created_at),
        updated_at: str(r.updated_at),
        trace_id: str(meta?.alpha_trace_id),
        total_input_tokens: count(r.total_input_tokens),
        total_output_tokens: count(r.total_output_tokens),
        total_tokens: count(r.total_tokens),
        llm_call_count: count(r.llm_call_count),
        lead_agent_tokens: count(r.lead_agent_tokens),
        subagent_tokens: count(r.subagent_tokens),
        middleware_tokens: count(r.middleware_tokens),
        message_count: count(r.message_count),
        input: input.messages,
        input_readable: input.readable,
        token_usage_by_model: byModel && byModel.length > 0 ? byModel : null,
    };
}
/** `GET /threads/{id}/runs/{rid}` — the run's own record and terminal state. */
export async function fetchRunRecord(threadId, runId) {
    const d = await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}`);
    return toRunRecord(d);
}
export const RUN_PAGE_LIMIT = 50;
export const RUN_PAGE_MAX_LIMIT = 200;
/**
 * One keyset page of a thread's runs, newest first.
 *
 * `before_created_at` and `before_run_id` are the server's own cursor and must
 * travel together — one alone is a 422, so an incomplete cursor is not sent.
 */
export async function fetchRunPage(threadId, query = {}) {
    const limit = Math.min(Math.max(Math.trunc(count(query.limit) ?? RUN_PAGE_LIMIT), 1), RUN_PAGE_MAX_LIMIT);
    const params = new URLSearchParams({ limit: String(limit) });
    const beforeCreatedAt = str(query.beforeCreatedAt);
    const beforeRunId = str(query.beforeRunId);
    if (beforeCreatedAt && beforeRunId) {
        params.set("before_created_at", beforeCreatedAt);
        params.set("before_run_id", beforeRunId);
    }
    const body = rec(await get(`/threads/${encodeURIComponent(threadId)}/runs/page?${params.toString()}`));
    const data = body && Array.isArray(body.data) ? body.data : null;
    if (!data)
        throw new Error("The server returned an unreadable run page.");
    return {
        runs: data.map(toRunRecord),
        hasMore: body.has_more === true,
        nextBeforeCreatedAt: str(body.next_before_created_at),
        nextBeforeRunId: str(body.next_before_run_id),
    };
}
/**
 * One keyset page of runs OLDER than a cursor.
 *
 * This is how a run the newest page does not contain is reached at all: the
 * cursor is the server's own `next_before_*` pair, and an incomplete pair is
 * refused rather than sent, because the route 422s on one cursor field alone.
 */
export async function fetchOlderRuns(threadId, beforeCreatedAt, beforeRunId, limit = RUN_PAGE_LIMIT) {
    const created = str(beforeCreatedAt);
    const runId = str(beforeRunId);
    if (!created || !runId) {
        // No complete cursor is not a reason to re-read the newest page: the caller
        // asked for older runs and there is nowhere to start from.
        return { runs: [], hasMore: false, nextBeforeCreatedAt: null, nextBeforeRunId: null };
    }
    const page = await fetchRunPage(threadId, { limit, beforeCreatedAt: created, beforeRunId: runId });
    return {
        runs: page.runs,
        hasMore: page.hasMore,
        nextBeforeCreatedAt: page.nextBeforeCreatedAt,
        nextBeforeRunId: page.nextBeforeRunId,
    };
}
/** Page cap for one bounded history walk. */
export const RUN_LIST_MAX_PAGES = 4;
/**
 * The newest runs for a thread, following the server's keyset cursor.
 *
 * Bounded on purpose: a thread with thousands of runs must not pull all of them
 * into a picker, and a stopped walk says so rather than pretending the list is
 * the whole history.
 */
export async function fetchRecentRuns(threadId, maxRuns = 100) {
    const cap = Math.max(1, Math.trunc(maxRuns));
    const runs = [];
    let beforeCreatedAt = null;
    let beforeRunId = null;
    for (let page = 0; page < RUN_LIST_MAX_PAGES; page++) {
        const result = await fetchRunPage(threadId, { limit: RUN_PAGE_LIMIT, beforeCreatedAt, beforeRunId });
        runs.push(...result.runs);
        if (!result.hasMore)
            return { runs: runs.slice(0, cap), complete: true };
        if (runs.length >= cap)
            return { runs: runs.slice(0, cap), complete: false };
        if (!result.nextBeforeCreatedAt || !result.nextBeforeRunId)
            return { runs, complete: false };
        beforeCreatedAt = result.nextBeforeCreatedAt;
        beforeRunId = result.nextBeforeRunId;
    }
    return { runs, complete: false };
}
const MESSAGE_PAGE_LIMIT = 100;
const MESSAGE_MAX_ROWS = 1000;
const MESSAGE_MAX_PAGES = 12;
function toTranscriptEntry(raw) {
    const row = rec(raw) ?? {};
    const message = rec(row.content) ?? {};
    const meta = rec(row.metadata) ?? {};
    const additional = rec(message.additional_kwargs) ?? {};
    const responseMeta = rec(message.response_metadata) ?? {};
    const eventType = str(row.event_type) ?? "unknown";
    const role = str(message.type) ?? str(message.role);
    const body = messageBody(message.content);
    const declared = str(row.category);
    let kind = "unknown";
    if (eventType === "llm.human.input")
        kind = "prompt";
    else if (eventType === "llm.ai.response")
        kind = "answer";
    else if (eventType === "llm.tool.result")
        kind = "tool_result";
    else if (role === "human")
        kind = "prompt";
    else if (role === "ai")
        kind = "answer";
    else if (role === "tool")
        kind = "tool_result";
    else if (role !== null)
        kind = "note";
    return {
        seq: count(row.seq),
        eventType,
        category: declared ?? "unknown",
        createdAt: str(row.created_at),
        kind,
        role,
        messageId: str(message.id),
        text: body.text,
        textOpaque: !body.readable,
        caller: str(meta.caller) ?? str(additional.caller),
        model: str(responseMeta.model_name) ?? str(meta.model_name),
        message,
    };
}
/**
 * The run's messages, oldest first, paged with the server's `after_seq`.
 *
 * The endpoint returns `{data, has_more}` with no total, so the walk follows
 * `has_more` and stops on a page with no usable `seq` — reporting
 * `complete: false` rather than presenting a prefix as the whole transcript.
 * Rows the server marked `hide_from_ui` are counted, not rendered.
 */
export async function fetchRunTranscript(threadId, runId) {
    const base = `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/messages`;
    const entries = [];
    let hiddenCount = 0;
    let afterSeq = null;
    for (let page = 0; page < MESSAGE_MAX_PAGES; page++) {
        const params = new URLSearchParams({ limit: String(MESSAGE_PAGE_LIMIT) });
        if (afterSeq !== null)
            params.set("after_seq", String(afterSeq));
        const body = rec(await get(`${base}?${params.toString()}`));
        const data = body && Array.isArray(body.data) ? body.data : null;
        if (!data)
            throw new Error("The server returned an unreadable message page.");
        for (const row of data) {
            const message = rec(rec(row)?.content) ?? {};
            const additional = rec(message.additional_kwargs) ?? {};
            if (additional.hide_from_ui === true) {
                hiddenCount += 1;
                continue;
            }
            entries.push(toTranscriptEntry(row));
        }
        if (body.has_more !== true)
            return { entries, complete: true, hiddenCount };
        const lastSeq = count(rec(data[data.length - 1])?.seq);
        // `after_seq` is validated as >= 1 by the server, so a row without a
        // usable seq ends the walk instead of issuing a request it would reject.
        if (lastSeq === null || lastSeq < 1)
            return { entries, complete: false, hiddenCount };
        if (afterSeq !== null && lastSeq <= afterSeq)
            return { entries, complete: false, hiddenCount };
        if (entries.length >= MESSAGE_MAX_ROWS)
            return { entries, complete: false, hiddenCount };
        afterSeq = lastSeq;
    }
    return { entries, complete: false, hiddenCount };
}
/** The prompts the user actually sent for this run, in order. */
export function transcriptPrompts(transcript) {
    return transcript.entries.filter((entry) => entry.kind === "prompt");
}
/**
 * The run's final answer — the last assistant row that carries text.
 *
 * A `llm.ai.response` row that only issued tool calls has empty text; treating
 * it as the answer would put a blank bubble where the answer should be.
 */
export function finalAnswer(transcript) {
    for (let i = transcript.entries.length - 1; i >= 0; i--) {
        const entry = transcript.entries[i];
        if (entry.kind !== "answer")
            continue;
        if (entry.text !== null && entry.text.trim() !== "")
            return entry;
    }
    return null;
}
/**
 * Which models actually served this run, from `response_metadata.model_name`.
 *
 * `RunResponse.model` is **not** this. It is `RunRecord.model_name`, which
 * `runtime/runs/worker.py` persists from `LeadAgentAssembly.effective_model` —
 * the configured Alpha model name (`alpha-free`). The model that produced the
 * tokens is the provider's own name on each `llm.ai.response`
 * (`opencode-zen:space-bunny-free`). Showing only the first tells an operator
 * which model was *requested* and leaves them unable to say which one answered.
 *
 * Rows are counted rather than deduplicated silently: a run that fell back
 * across two providers names both, and "one model" must never be printed for it.
 */
export function servingModelsFrom(transcript, recordModel) {
    const byModel = new Map();
    for (const entry of transcript?.entries ?? []) {
        if (entry.kind !== "answer")
            continue;
        if (entry.model === null)
            continue;
        byModel.set(entry.model, (byModel.get(entry.model) ?? 0) + 1);
    }
    const models = byModel.size === 0 ? null : [...byModel.entries()].map(([model, responses]) => ({ model, responses }));
    const differs = models !== null && recordModel !== null && models.some((entry) => entry.model !== recordModel);
    return { models, differsFromRecord: differs };
}
const MESSAGE_COUNT_PAGE = 200;
const MESSAGE_COUNT_MAX_ROWS = 4000;
const MESSAGE_COUNT_MAX_PAGES = 20;
/**
 * How many messages one run recorded, following `has_more` until the server
 * says there are no more or the bounded walk stops.
 *
 * `partial: true` is a real answer about the read, not about the run: the
 * caller must then present the count as a floor ("N+"), never as the total.
 */
export async function fetchRunMessageCount(threadId, runId) {
    const base = `/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/messages`;
    // Named `seen`, not `count`: a local `count` would shadow the `count()` reader
    // this module uses everywhere else, and the shadowed call is a tsc error.
    let seen = 0;
    let afterSeq = null;
    for (let page = 0; page < MESSAGE_COUNT_MAX_PAGES; page++) {
        const params = new URLSearchParams({ limit: String(MESSAGE_COUNT_PAGE) });
        if (afterSeq !== null)
            params.set("after_seq", String(afterSeq));
        const body = rec(await get(`${base}?${params.toString()}`));
        const data = body && Array.isArray(body.data) ? body.data : null;
        if (!data)
            throw new Error("The server returned an unreadable message page.");
        seen += data.length;
        if (body.has_more !== true)
            return { count: seen, partial: false };
        const lastSeq = count(rec(data[data.length - 1])?.seq);
        if (lastSeq === null || lastSeq < 1)
            return { count: seen, partial: true };
        if (afterSeq !== null && lastSeq <= afterSeq)
            return { count: seen, partial: true };
        if (seen >= MESSAGE_COUNT_MAX_ROWS)
            return { count: seen, partial: true };
        afterSeq = lastSeq;
    }
    return { count: seen, partial: true };
}
/* ── tool calls ───────────────────────────────────────────────────────────── */
/**
 * A narrow, disclosed detector for a result whose *text* is an error while the
 * run's journalled status claims success.
 *
 * It exists because the run journal and the checkpoint message disagree in real
 * runs: a `read_file` of a missing file is journalled as `status: "success"`
 * with an empty `additional_kwargs`, while the same run's tool meta records
 * `status: "error"`. The inspector neither invents a verdict from the text nor
 * hides the run's own status — it shows both and names the conflict.
 */
const ERROR_TEXT = /^\s*(error\b|traceback\b|exception\b|fatal\b|command not found\b)/i;
/**
 * The shell's own trailing exit marker — the second kind of output that reads
 * as an error while the run's status says `success`.
 *
 * A nonzero shell exit does not raise: every sandbox provider *appends* the
 * marker to otherwise ordinary output (`local_sandbox.py`,
 * `e2b_sandbox.py`, `opensandbox`, `tenki`, `boxlite`) and `alpha_tool_meta`
 * still reports `success`, which is exactly the trap `subagents/executor.py::
 * _bash_evidence_status` documents ("a nonzero bash exit returns ordinary text
 * that `alpha_tool_meta` still reports as success"). Without this, a failed
 * `bash` call is the one failure the inspector's own detector cannot see: the
 * body starts with the command's stdout, not with `Error:`.
 *
 * Both marker spellings are accepted, and the shapes are the backend's:
 * ``Exit Code: -?\d+`` at the tail, and the whole-trimmed
 * `Command exited with code -?\d+` a remote provider emits for a silent
 * command. A zero exit is a success and is never flagged.
 */
const SHELL_EXIT_MARKER = /(?:^|\n)Exit Code: (-?\d+)\s*$|^Command exited with code (-?\d+)\s*$/;
function nonzeroShellExit(resultText) {
    if (resultText === null)
        return null;
    const match = SHELL_EXIT_MARKER.exec(resultText);
    if (!match)
        return null;
    const code = Number(match[1] ?? match[2]);
    return Number.isFinite(code) && code !== 0 ? code : null;
}
function argsText(args) {
    if (args === null || args === undefined)
        return null;
    if (typeof args === "string")
        return args;
    try {
        return JSON.stringify(args, null, 2);
    }
    catch {
        return null;
    }
}
function baseCall(id, name) {
    return {
        id,
        name,
        args: null,
        argsText: null,
        callSeq: null,
        callAt: null,
        caller: null,
        status: null,
        statusVerbatim: null,
        resultText: null,
        resultSeq: null,
        resultAt: null,
        unattributed: false,
        statusConflictsOutput: false,
        shellExitCode: null,
        artifact: null,
    };
}
/**
 * Join a run's `llm.ai.response` calls to their `llm.tool.result` rows.
 *
 * A call with no result keeps `status: null` (rendered "no result reported", not
 * success). A result whose `tool_call_id` matches no call is kept as an
 * `unattributed` row rather than dropped or guessed onto another call. Verdicts
 * come from `honestToolStatus` — the same resolver the live transcript uses — so
 * the two surfaces cannot disagree about one call.
 */
export function toolCallsFrom(transcript) {
    const calls = [];
    const byId = new Map();
    let unattributedCount = 0;
    for (const entry of transcript.entries) {
        if (entry.kind !== "answer")
            continue;
        const declared = entry.message.tool_calls;
        if (!Array.isArray(declared))
            continue;
        for (const raw of declared) {
            const call = rec(raw);
            if (!call)
                continue;
            const id = str(call.id);
            const record = {
                ...baseCall(id, str(call.name)),
                args: call.args ?? null,
                argsText: argsText(call.args),
                callSeq: entry.seq,
                callAt: entry.createdAt,
                caller: entry.caller,
            };
            calls.push(record);
            if (id)
                byId.set(id, record);
        }
    }
    for (const entry of transcript.entries) {
        if (entry.kind !== "tool_result")
            continue;
        const id = str(entry.message.tool_call_id);
        const statusVerbatim = str(entry.message.status);
        const resultText = text(entry.message.content);
        const status = honestToolStatus(entry.message);
        const artifact = entry.message.artifact ?? null;
        // Two independent ways a persisted result can say "this failed" while the
        // run's own status field says `success`: a body that opens with an error
        // word, and a nonzero shell exit the sandbox appended to ordinary output.
        // Neither is turned into a verdict — both only raise the conflict flag, and
        // the exit code is carried so the panel can show the run's own evidence.
        const shellExitCode = nonzeroShellExit(resultText);
        const conflicts = status === "completed" &&
            ((resultText !== null && ERROR_TEXT.test(resultText)) || shellExitCode !== null);
        const target = id ? byId.get(id) : undefined;
        if (!target) {
            // Keep the result: dropping it would make a recorded result look absent.
            unattributedCount += 1;
            const orphan = baseCall(id, str(entry.message.name));
            orphan.unattributed = true;
            orphan.status = status;
            orphan.statusVerbatim = statusVerbatim;
            orphan.resultText = resultText;
            orphan.resultSeq = entry.seq;
            orphan.resultAt = entry.createdAt;
            orphan.caller = entry.caller;
            orphan.artifact = artifact;
            orphan.statusConflictsOutput = conflicts;
            orphan.shellExitCode = shellExitCode;
            calls.push(orphan);
            continue;
        }
        target.status = status;
        target.statusVerbatim = statusVerbatim;
        target.resultText = resultText;
        target.resultSeq = entry.seq;
        target.resultAt = entry.createdAt;
        if (target.name === null)
            target.name = str(entry.message.name);
        if (target.artifact === null)
            target.artifact = artifact;
        target.statusConflictsOutput = conflicts;
        target.shellExitCode = shellExitCode;
    }
    return { calls, unattributedCount };
}
function toTimelineEvent(event) {
    const meta = rec(event.metadata) ?? {};
    return {
        seq: event.seq,
        eventType: event.event_type,
        category: event.category,
        createdAt: event.created_at,
        severity: runEventSeverity(event),
        taskId: str(meta.task_id) ?? event.task_id,
        content: event.content,
        metadata: meta,
    };
}
/**
 * One run's full event stream, oldest first, over the server's own cursor.
 *
 * Every category is read — `trace`, `middleware`, `subagent` and `workspace`
 * rows are the only place some of a run's decisions are recorded at all.
 */
export async function fetchRunTimeline(threadId, runId) {
    const page = await fetchRunEventsPage(threadId, runId);
    return { events: page.events.map(toTimelineEvent), complete: page.complete };
}
/**
 * The run's terminal failure, read from its own `run.error` event.
 *
 * The point of this derivation is the pairing. `RunRecord.error` is the string
 * the worker persisted, and the SSE `error` frame carries `code` + `message`
 * straight from `errors/registry.py`. `RUN_QUOTA_EXCEEDED` claims the exception
 * types `BudgetExceeded`, `TokenBudgetExceeded` **and `RecursionLimit`**, under
 * the single message "A run or token budget for this thread is exhausted" — so
 * a run that died of LangGraph's step limit is told a budget ran out. The code
 * is reported with the real `error_type` beside it so that claim can be checked
 * instead of believed.
 *
 * A run with no `run.error` event yields `null`: that is the server's answer,
 * not a failure to read one. The first error event in store order wins, which is
 * the same "first code wins" rule the worker applies to its own publication.
 */
export function runFailureFrom(timeline) {
    const event = timeline?.events.find((item) => item.eventType === "run.error" || item.eventType === "llm.error");
    if (!event)
        return null;
    const meta = event.metadata;
    return {
        code: str(meta.error_code),
        errorType: str(meta.error_type),
        message: str(meta.error_message),
        severity: str(meta.severity),
        retryable: typeof meta.retryable === "boolean" ? meta.retryable : null,
        recovery: str(meta.recovery),
        correlationId: str(meta.error_correlation_id),
        detail: text(event.content),
        seq: event.seq,
        createdAt: event.createdAt,
    };
}
function toWorkspaceFile(raw) {
    const f = rec(raw) ?? {};
    return {
        path: str(f.path),
        status: str(f.status) ?? str(f.kind),
        root: str(f.root),
        sizeBefore: count(f.size_before),
        sizeAfter: count(f.size_after),
        binary: flag(f.binary),
        sensitive: flag(f.sensitive),
        diff: text(f.diff),
        diffUnavailableReason: str(f.diff_unavailable_reason),
        diffTruncated: flag(f.diff_truncated),
        additions: count(f.additions),
        deletions: count(f.deletions),
    };
}
function toSummary(raw) {
    const s = rec(raw);
    if (!s)
        return null;
    return {
        created: count(s.created),
        modified: count(s.modified),
        deleted: count(s.deleted),
        symlinkCreated: count(s.symlink_created),
        additions: count(s.additions),
        deletions: count(s.deletions),
        truncated: flag(s.truncated),
    };
}
/**
 * `GET .../workspace-changes` — the run's own before/after comparison.
 *
 * A payload with no `summary` object is reported as `summary: null` (unknown),
 * never as a set of zeros.
 */
export async function fetchWorkspaceChangesForRun(threadId, runId) {
    const body = rec(await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/workspace-changes`));
    if (!body)
        throw new Error("The server returned an unreadable workspace-change report.");
    const files = Array.isArray(body.files) ? body.files.map(toWorkspaceFile) : [];
    return {
        available: flag(body.available),
        version: count(body.version),
        summary: toSummary(body.summary),
        files,
    };
}
/**
 * How many files a run changed — or `null` when the Gateway could not say.
 *
 * `available: false` means the server could not compare this run's workspace
 * snapshots at all. The counts it sends alongside that answer are not a
 * measurement, so this returns the honest unknown rather than `0`: a summary
 * tile that reads "0 file changes" claims the run touched nothing, which is a
 * different claim from "the comparison is unavailable".
 */
export function workspaceChangeCount(changes) {
    if (changes.available !== true)
        return null;
    return changes.files.length;
}
function stringList(value) {
    if (!Array.isArray(value))
        return [];
    return value.filter((item) => typeof item === "string");
}
/** `null` when the run recorded no delivery event at all. */
export function deliveryFrom(timeline) {
    const event = timeline.events.find((item) => item.eventType === "run.delivery");
    if (!event)
        return null;
    const content = rec(event.content) ?? {};
    const verification = rec(content.verification) ?? {};
    const byTool = {};
    const rawByTool = rec(content.by_tool);
    if (rawByTool) {
        for (const [tool, value] of Object.entries(rawByTool))
            byTool[tool] = stringList(value);
    }
    return {
        presented: count(content.presented),
        stage: str(content.stage),
        satisfied: flag(content.satisfied),
        verificationSource: str(verification.source),
        requirement: str(verification.requirement),
        paths: stringList(content.paths),
        producedPaths: stringList(content.produced_paths),
        presentedPaths: stringList(content.presented_paths),
        matchedPaths: stringList(content.matched_paths),
        byTool,
        seq: event.seq,
        createdAt: event.createdAt,
    };
}
/** `GET .../artifacts/archive` — the manifest for the run's downloadable zip. */
export async function fetchArtifactArchiveManifest(threadId, runId) {
    const body = rec(await get(`/threads/${encodeURIComponent(threadId)}/runs/${encodeURIComponent(runId)}/artifacts/archive`));
    if (!body)
        throw new Error("The server returned an unreadable artifact-archive manifest.");
    return { fileCount: count(body.file_count) };
}
/**
 * Artifacts attached to this run's tool results, in the order they were
 * recorded. A run with none yields an empty list, which means the server
 * recorded none — not that delivery failed; that is the receipt's own claim.
 */
export function artifactsFrom(calls) {
    const artifacts = [];
    for (const call of calls) {
        if (call.artifact === null || call.artifact === undefined)
            continue;
        artifacts.push({
            toolCallId: call.id,
            toolName: call.name,
            artifact: call.artifact,
            seq: call.resultSeq,
            createdAt: call.resultAt,
        });
    }
    return artifacts;
}
/**
 * `GET /threads/{id}/token-usage` — the thread's totals and its context
 * occupancy. This is thread-wide, so it is labelled as such and never presented
 * as one run's cost.
 */
export async function fetchThreadTokenUsage(threadId) {
    const body = rec(await get(`/threads/${encodeURIComponent(threadId)}/token-usage`));
    if (!body)
        throw new Error("The server returned an unreadable token-usage report.");
    const context = rec(body.context_usage);
    return {
        threadId: str(body.thread_id),
        totalTokens: count(body.total_tokens),
        totalInputTokens: count(body.total_input_tokens),
        totalOutputTokens: count(body.total_output_tokens),
        totalRuns: count(body.total_runs),
        contextUsage: context
            ? {
                tokenCount: count(context.token_count),
                maxContextTokens: count(context.max_context_tokens),
                percentage: count(context.percentage),
                /*
                  `pressure` is `null` in two distinct cases, and the caller must keep
                  them apart:
      
                  * the key is absent — an older Gateway that has no `context_window`
                    policy, so it computed no band. The panel says "not reported by
                    this Gateway" rather than showing a band.
                  * `band` is `"unknown"` with every derived field `null` — this
                    Gateway *does* measure pressure, but the thread's model declares
                    no window, so "how full is it" is unanswerable.
      
                  Neither may be rendered as a number or as `nominal`.
                */
                pressure: rec(context.pressure)
                    ? {
                        band: str(rec(context.pressure)?.band) ?? "unknown",
                        occupancyTokens: count(rec(context.pressure)?.occupancy_tokens) ?? 0,
                        declaredInputWindow: count(rec(context.pressure)?.declared_input_window),
                        usableInputWindow: count(rec(context.pressure)?.usable_input_window),
                        headroomTokens: count(rec(context.pressure)?.headroom_tokens),
                        reservedTokens: count(rec(context.pressure)?.reserved_tokens) ?? 0,
                        occupancyFraction: count(rec(context.pressure)?.occupancy_fraction),
                        reason: str(rec(context.pressure)?.reason) ?? "not_reported",
                    }
                    : null,
            }
            : null,
    };
}
function toDelegation(raw) {
    const d = rec(raw) ?? {};
    return {
        id: str(d.id),
        runId: str(d.run_id),
        description: str(d.description),
        subagentType: str(d.subagent_type),
        status: str(d.status),
        stopReason: str(d.stop_reason),
        resultBrief: str(d.result_brief),
        createdAt: str(d.created_at),
    };
}
/**
 * `GET /threads/{id}/state` → `values.delegations`, newest last.
 *
 * This is the thread's whole ledger, so the read is honest about that: an
 * absent channel is `null` (unknown), an empty list is the server's own answer,
 * and neither is "this run delegated nothing".
 */
export async function fetchThreadDelegations(threadId) {
    const body = rec(await get(`/threads/${encodeURIComponent(threadId)}/state`));
    if (!body)
        throw new Error("The server returned an unreadable thread state.");
    const values = rec(body.values);
    if (!values)
        throw new Error("The server returned a thread state with no channel values.");
    const raw = values.delegations;
    if (raw === undefined || raw === null)
        return null;
    if (!Array.isArray(raw))
        throw new Error("The server returned a delegation ledger that is not a list.");
    return raw.map(toDelegation);
}
/**
 * The delegations this run made, in ledger order.
 *
 * An entry with no `run_id` is **excluded** and counted, not folded in: legacy
 * history predates the tag, and attributing an untagged delegation to whichever
 * run happens to be open is the exact misreading this panel exists to prevent.
 *
 * An absent ledger — `null` for "the Gateway sent no channel", `undefined` for
 * "this read never ran" — yields no delegations rather than throwing, so a
 * caller holding a partial read degrades its own panel instead of blanking the
 * whole inspector.
 */
export function delegationsForRun(ledger, runId) {
    if (!Array.isArray(ledger) || typeof runId !== "string")
        return { delegations: [], unattributed: 0 };
    const delegations = [];
    let unattributed = 0;
    for (const entry of ledger) {
        if (entry.runId === null)
            unattributed += 1;
        else if (entry.runId === runId)
            delegations.push(entry);
    }
    return { delegations, unattributed };
}
/** True for a delegation status the backend treats as a terminal outcome. */
const TERMINAL_DELEGATION_STATUSES = new Set([
    "completed",
    "failed",
    "cancelled",
    "timed_out",
    "polling_timed_out",
]);
export function isTerminalDelegation(status) {
    return status !== null && TERMINAL_DELEGATION_STATUSES.has(status);
}
/* ── display helpers ──────────────────────────────────────────────────────── */
/** Counts and other measured numbers: a real value, or the honest unknown. */
export const UNKNOWN_VALUE = "—";
export function formatCount(value) {
    return value === null ? UNKNOWN_VALUE : String(value);
}
/** A percentage the server computed; `null` stays unknown rather than `0%`. */
export function formatPercentage(value) {
    return value === null ? UNKNOWN_VALUE : `${value.toFixed(1)}%`;
}
/**
 * The terminal-status wording for a run record.
 *
 * The status string is returned untouched; only the *presentation* differs, and
 * an unreported status is never described as `running` or as finished.
 */
export function terminalStatusLabel(status) {
    if (status === null)
        return "terminal status not reported";
    return status;
}
/** True only for a status the run record actually reported as complete. */
export function isTerminalSuccess(status) {
    return status === "success";
}
/**
 * True when the run record still reports an active status.
 *
 * A streaming run must never render as finished, so the inspector gates every
 * "this run is over" statement on the record's own status. An unknown status is
 * NOT treated as active or as finished — it is simply not known.
 */
const ACTIVE_STATUSES = new Set(["running", "pending", "queued", "in_progress"]);
export function isActive(status) {
    return status !== null && ACTIVE_STATUSES.has(status);
}
