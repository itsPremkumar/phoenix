"use client";
import { jsxs as _jsxs, jsx as _jsx, Fragment as _Fragment } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/jsx-runtime.js";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/index.js";
import { AlertTriangle, Boxes, Check, Coins, FileDiff, Gauge, History, Link2, MessagesSquare, Package, RefreshCw, Search, Terminal, } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/lucide-react/dist/esm/lucide-react.js";
import { Section, EmptyState, ErrorBox, Badge, Btn, SkeletonList, inputCls } from "./ui.mjs";
import { errMsg } from "./http.mjs";
import { applyRunFilter, parseRunInspectorHash, runInspectorHash, runPermalink } from "./runs-inspector-picker.mjs";
import { absoluteStamp, clockTime } from "./time.mjs";
import { artifactsFrom, delegationsForRun, deliveryFrom, fetchArtifactArchiveManifest, fetchRecentRuns, fetchOlderRuns, fetchRunRecord, fetchRunVerification, recheckRunVerification, fetchRunTimeline, fetchRunTranscript, fetchThreadDelegations, fetchThreadTokenUsage, fetchWorkspaceChangesForRun, finalAnswer, formatPercentage, isActive, isTerminalDelegation, isTerminalSuccess, runFailureFrom, servingModelsFrom, toolCallsFrom, transcriptPrompts, } from "./runs-inspector.mjs";
import { formatTokenCount } from "./runs.mjs";
import { bandLabel, bandTone } from "./context-window.mjs";
import { toolStatusView } from "./ToolPill.mjs";
import { RunInspectorTimeline } from "./RunInspectorTimeline.mjs";
/** Tone -> Tailwind class, mirroring the panel's own palette. */
function pressureToneClass(band) {
    switch (bandTone(band)) {
        case "green":
            return "text-emerald-600 dark:text-emerald-400";
        case "amber":
            return "text-amber-600 dark:text-amber-400";
        case "red":
            return "text-red-600 dark:text-red-400";
        default:
            return "text-muted-foreground";
    }
}
/**
 * A tone for the run's own status word.
 *
 * The word itself is always rendered verbatim next to the badge. Only the
 * colour is a presentation choice, and an unreported status is grey — never
 * blue (which would claim it is running) and never green.
 */
function statusTone(status) {
    if (status === null)
        return "gray";
    if (status === "success" || status === "completed")
        return "green";
    if (status === "running" || status === "pending" || status === "queued" || status === "in_progress")
        return "blue";
    if (status === "error" || status === "failed" || status === "timed_out" || status === "interrupted")
        return "red";
    return "gray";
}
/** A time the server gave us, or the honest "not reported". */
function stamp(value) {
    return absoluteStamp(value) ?? "time not reported";
}
function shortTime(value) {
    return clockTime(value) ?? "--:--";
}
/**
 * A measured number as a `Measured` value, or `null` for the honest unknown.
 *
 * `formatCount` returns the `—` glyph for `null`, and a `Measured` tile that
 * receives a string cannot tell that glyph from a real value — which is how a
 * summary the Gateway declined to send once rendered as six bare dashes under
 * six confident labels. `null` is what makes the tile say "not reported".
 */
function measured(value) {
    return value === null ? null : String(value);
}
function Panel(props) {
    return (_jsxs("section", { className: "rounded-2xl border border-border/60 bg-card p-4 space-y-3", children: [_jsxs("div", { className: "flex items-center justify-between gap-2 flex-wrap", children: [_jsxs("h3", { className: "text-sm font-semibold flex items-center gap-1.5", children: [props.icon, props.title] }), props.aside] }), props.children] }));
}
/**
 * One measured stat, self-describing on its own.
 *
 * Three rules, each from a way this read was previously misread:
 *
 *  - **A value is never a bare number.** `title` and `aria-label` name the unit
 *    and the surface the number came from, so `52.9k` is legible on its own and
 *    a screen reader announces "52.9k, total tokens, from this run's record"
 *    rather than just the digits.
 *  - **`null` says which of the three unknowns it is.** "not reported" (the
 *    Gateway sent no value) is distinct from a measured `0` and from a value
 *    that does not apply to this run. A bare em dash claimed all three at once.
 *  - **The dash is never printed on its own.** `UNKNOWN_VALUE` is a glyph for
 *    use inside prose; alone in a stat tile it is the ambiguity this component
 *    exists to remove.
 */
function Measured(props) {
    const unknown = props.value === null;
    // The label already names the scope, so the unknown sentence does not repeat
    // it — "the Gateway sent no total tokens this run for this run" reads like a
    // bug in the copy even when the underlying claim is right.
    const described = unknown
        ? `not reported — the Gateway sent no value for ${props.label}`
        : `${props.value}${props.title ? `, ${props.title}` : `, ${props.label}`}`;
    return (_jsxs("div", { className: "rounded-xl bg-muted/40 px-2.5 py-2", title: described, "aria-label": `${props.label}: ${described}`, role: "group", children: [_jsx("div", { className: "text-[11px] font-mono break-all", children: props.value === null ? (_jsx("span", { className: "italic text-muted-foreground", children: "not reported" })) : props.render ? (props.render(props.value)) : (props.value) }), _jsx("div", { className: "text-[10px] text-muted-foreground mt-0.5", children: props.label })] }));
}
function Json(props) {
    const limit = props.maxChars ?? 4000;
    let body = null;
    try {
        body = typeof props.value === "string" ? props.value : JSON.stringify(props.value, null, 2);
    }
    catch {
        body = null;
    }
    if (body === null) {
        return _jsxs("p", { className: "text-[11px] italic text-muted-foreground", children: [props.label, " could not be read."] });
    }
    const truncated = body.length > limit;
    return (_jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[10px] font-semibold text-muted-foreground", children: props.label }), _jsx("pre", { className: "rounded-lg bg-muted/40 px-2 py-1.5 text-[10px] font-mono whitespace-pre-wrap break-all max-h-72 overflow-y-auto", children: truncated ? `${body.slice(0, limit)}\n… [+${body.length - limit} chars truncated]` : body })] }));
}
/* ── terminal status ──────────────────────────────────────────────────────── */
/**
 * The run's terminal state, from the run record plus the two facts the record
 * cannot carry on its own.
 *
 * A run that is still active is stated as active and nothing below is allowed
 * to imply it finished. A completed run is labelled `completed` in words and is
 * never called verified: this panel reports what the Gateway recorded, and the
 * Gateway records no verification verdict for a chat run.
 *
 * Two fields here used to be collapsed into one each, and each collapse cost
 * the operator a fact:
 *
 *  - `run.model` is the **configured** Alpha model name (`alpha-free`). The
 *    model that actually answered is `response_metadata.model_name` on the
 *    run's own model responses (`opencode-zen:space-bunny-free`). One tile
 *    labelled "model that served the run" printed the alias, so nobody could
 *    tell which model was really on the other end. They are two tiles now.
 *  - The run's `error` string and the error **code** are different claims.
 *    `RUN_QUOTA_EXCEEDED` also claims `RecursionLimit`, so its message can
 *    describe a budget that was never exhausted; the real `error_type` is
 *    shown beside it.
 *
 * `serving` and `failure` are optional so a caller holding a partial read — or
 * an integration that has not adopted them — degrades to the honest unknown
 * instead of throwing and blanking the panel.
 */
export function RunStatusPanel(props) {
    const { record } = props;
    const active = isActive(record.status);
    const serving = props.serving ?? { models: null, differsFromRecord: false };
    const servingLabel = serving.models === null ? null : serving.models.map((entry) => entry.model).join(", ");
    return (_jsxs(Panel, { title: "Terminal status", icon: _jsx(Gauge, { className: "size-4 text-primary" }), aside: _jsx(Badge, { tone: statusTone(record.status), children: record.status ?? "status not reported" }), children: [props.error ? (_jsx(ErrorBox, { message: `The run record could not be read, so this run's own status, error and model are unknown — the panels below are separate reads. (${props.error})` })) : null, _jsx("p", { className: "text-[11px] text-muted-foreground", children: active
                    ? "The Gateway still reports this run as active. Nothing here is a finished result yet."
                    : record.status === null
                        ? "The Gateway did not report a status for this run, so whether it finished is unknown."
                        : isTerminalSuccess(record.status)
                            ? `The Gateway recorded this run as ${record.status}. Completed is not the same as verified: this run carries no verification verdict.`
                            : `The Gateway recorded this run as ${record.status}.` }), _jsxs("div", { className: "grid grid-cols-2 lg:grid-cols-4 gap-2", children: [_jsx(Measured, { label: "run id", value: record.run_id, title: "from the run record" }), _jsx(Measured, { label: "model the run was configured with", value: record.model, title: "the Alpha model name this run resolved to \u2014 not the provider that answered" }), _jsx(Measured, { label: "model that actually served this run", value: servingLabel, title: "response_metadata.model_name, as the provider reported it on this run's own model responses" }), _jsx(Measured, { label: "assistant", value: record.assistant_id, title: "from the run record" }), _jsx(Measured, { label: "trace id", value: record.trace_id, title: "metadata.alpha_trace_id on the run record" }), _jsx(Measured, { label: "created", value: record.created_at, render: (v) => stamp(v), title: "run record created_at" }), _jsx(Measured, { label: "last updated", value: record.updated_at, render: (v) => stamp(v), title: "run record updated_at" }), _jsx(Measured, { label: "stop reason", value: record.stop_reason, title: "run record stop_reason" }), _jsx(Measured, { label: "multitask strategy", value: record.multitask_strategy, title: "run record multitask_strategy" })] }), serving.differsFromRecord && serving.models !== null ? (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["Those are two different names for two different things.", " ", _jsx("span", { className: "font-mono", children: record.model }), " is the configured Alpha model this run asked for; the model that produced its answers reported itself as", " ", serving.models.map((entry) => entry.model).join(", "), "."] })) : null, record.error ? (_jsxs("div", { className: "rounded-xl border border-destructive/40 bg-destructive/5 px-3 py-2 space-y-1", children: [_jsxs("p", { className: "text-[11px] font-semibold text-destructive flex items-center gap-1.5", children: [_jsx(AlertTriangle, { className: "size-3.5" }), " The Gateway recorded this error for the run"] }), _jsx("p", { className: "text-[11px] font-mono whitespace-pre-wrap break-words", children: record.error })] })) : (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "No error was recorded for this run." })), props.failure ? (_jsxs("div", { className: "rounded-xl border border-border/60 bg-muted/30 px-3 py-2 space-y-1.5", children: [_jsxs("p", { className: "text-[11px] font-semibold flex items-center gap-1.5", children: [_jsx(Terminal, { className: "size-3.5" }), " The Gateway's own code for this failure"] }), _jsxs("div", { className: "grid grid-cols-2 lg:grid-cols-4 gap-2", children: [_jsx(Measured, { label: "error code", value: props.failure.code, title: "metadata.error_code on this run's own run.error event" }), _jsx(Measured, { label: "real error type", value: props.failure.errorType, title: "metadata.error_type \u2014 the exception class, which is what actually stopped the run" }), _jsx(Measured, { label: "severity", value: props.failure.severity, title: "metadata.severity" }), _jsx(Measured, { label: "suggested recovery", value: props.failure.recovery, title: "metadata.recovery" })] }), props.failure.message ? (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["The wording attached to that code, verbatim:", " ", _jsxs("span", { className: "font-mono text-foreground", children: ["\u201C", props.failure.message, "\u201D"] })] })) : null, props.failure.code && props.failure.errorType && props.failure.code !== props.failure.errorType ? (_jsxs("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: ["One code covers several causes, so its wording is not a statement about this run. The exception that actually stopped it was ", _jsx("span", { className: "font-mono", children: props.failure.errorType }), " \u2014 read the type, not the code's message, to know what happened. For example", " ", _jsx("span", { className: "font-mono", children: "RUN_QUOTA_EXCEEDED" }), " also claims", " ", _jsx("span", { className: "font-mono", children: "RecursionLimit" }), ", so a run that hit LangGraph's step limit is reported as \u201Ca run or token budget for this thread is exhausted\u201D when no budget was touched."] })) : null, props.failure.detail ? (_jsx("p", { className: "text-[11px] font-mono whitespace-pre-wrap break-words text-muted-foreground", children: props.failure.detail })) : null] })) : null] }));
}
/* ── the conversation ─────────────────────────────────────────────────────── */
function TranscriptBlock(props) {
    if (props.entries.length === 0) {
        return _jsx("p", { className: "text-[11px] text-muted-foreground", children: props.empty });
    }
    return (_jsx("ol", { className: "space-y-2", children: props.entries.map((entry, i) => {
            const isPrompt = entry.kind === "prompt";
            return (_jsxs("li", { className: `rounded-xl border px-3 py-2 ${isPrompt ? "border-primary/40 bg-primary/5" : "border-border/60 bg-muted/20"}`, children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap text-[10px] text-muted-foreground", children: [_jsx(Badge, { tone: isPrompt ? "blue" : "gray", children: entry.kind }), _jsx("span", { className: "font-mono", children: entry.eventType }), entry.seq !== null && _jsxs("span", { className: "font-mono", children: ["seq ", entry.seq] }), entry.caller && _jsx("span", { className: "font-mono", children: entry.caller }), entry.model && _jsx("span", { className: "font-mono", children: entry.model }), _jsx("span", { className: "ml-auto font-mono", title: stamp(entry.createdAt), children: shortTime(entry.createdAt) })] }), entry.text !== null && entry.text !== "" ? (_jsx("p", { className: "text-[12px] mt-1.5 whitespace-pre-wrap break-words", children: entry.text })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground mt-1.5", children: entry.textOpaque
                            ? "This row's content is not plain text, so it is not shown here."
                            : "This row carries no text content." }))] }, `${entry.seq ?? "?"}-${i}`));
        }) }));
}
/** The submitted prompt(s) and the final answer, in the order they happened. */
export function ConversationPanel(props) {
    const prompts = props.transcript ? transcriptPrompts(props.transcript) : [];
    const answer = props.transcript ? finalAnswer(props.transcript) : null;
    return (_jsx(Panel, { title: "Prompt and answer", icon: _jsx(MessagesSquare, { className: "size-4 text-primary" }), children: _jsxs("div", { className: "space-y-3", children: [_jsxs("div", { className: "space-y-1.5", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "What the run was given" }), props.record.input === null ? (_jsx("p", { className: "text-[11px] italic text-muted-foreground", children: props.record.input_readable
                                ? "The run record carries no input messages."
                                : "The run record's input is not in a readable message form, so it is not shown here." })) : props.record.input.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The run was created with an empty message list." })) : (_jsx("div", { className: "space-y-1.5", children: props.record.input.map((message, i) => (_jsxs("div", { className: "rounded-xl border border-border/60 bg-muted/20 px-3 py-2", children: [_jsxs("div", { className: "flex items-center gap-2 text-[10px] text-muted-foreground", children: [_jsx(Badge, { tone: "gray", children: message.role ?? "role not reported" }), _jsx("span", { children: "as submitted with the run" })] }), message.text !== null && message.text !== "" ? (_jsx("p", { className: "text-[12px] mt-1.5 whitespace-pre-wrap break-words", children: message.text })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground mt-1.5", children: "This message carries no readable text." }))] }, i))) }))] }), _jsxs("div", { className: "space-y-1.5", children: [_jsxs("p", { className: "text-[11px] font-semibold", children: ["The user\u2019s ", prompts.length === 1 ? "prompt" : `prompts (${prompts.length})`, " as the run recorded them"] }), props.error ? (_jsxs("p", { className: "text-[11px] text-destructive", children: ["The run's messages could not be read: ", props.error] })) : props.transcript === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the run\u2019s messages\u2026" })) : (_jsx(TranscriptBlock, { entries: prompts, empty: "The Gateway recorded no human input event for this run." }))] }), _jsxs("div", { className: "space-y-1.5", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "The final answer" }), props.error ? (_jsxs("p", { className: "text-[11px] text-destructive", children: ["The run's messages could not be read: ", props.error] })) : props.transcript === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the run\u2019s messages\u2026" })) : answer === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: props.transcript.entries.length === 0
                                ? "The Gateway recorded no messages for this run."
                                : "The run recorded assistant steps, but none of them carries answer text." })) : (_jsxs("div", { className: "rounded-xl border border-border/60 bg-muted/20 px-3 py-2", children: [_jsxs("div", { className: "flex items-center gap-2 text-[10px] text-muted-foreground", children: [_jsx("span", { className: "font-mono", children: answer.eventType }), answer.seq !== null && _jsxs("span", { className: "font-mono", children: ["seq ", answer.seq] }), answer.model && _jsx("span", { className: "font-mono", children: answer.model }), _jsx("span", { className: "ml-auto font-mono", title: stamp(answer.createdAt), children: shortTime(answer.createdAt) })] }), answer.text !== null ? (_jsx("p", { className: "text-[12px] mt-1.5 whitespace-pre-wrap break-words", children: answer.text })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground mt-1.5", children: "The answer row\u2019s content is not plain text, so it is not shown here." }))] }))] }), props.transcript && !props.transcript.complete && (_jsx("p", { className: "text-[11px] text-amber-600 dark:text-amber-400", children: "Partial: the bounded read of this run\u2019s messages stopped before the end of its history." })), props.transcript && props.transcript.hiddenCount > 0 && (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: [props.transcript.hiddenCount, " message row", props.transcript.hiddenCount === 1 ? " is" : "s are", " marked by the Gateway as hidden from the UI and ", props.transcript.hiddenCount === 1 ? "is" : "are", " counted here rather than shown."] }))] }) }));
}
/* ── tool calls ───────────────────────────────────────────────────────────── */
function ToolCallRow(props) {
    const { call } = props;
    // Reuse the transcript's own resolver so a call cannot read as successful in
    // one surface and failed in the other. `null` is the honest "no result".
    const view = toolStatusView((call.status ?? undefined));
    const conflicted = call.statusConflictsOutput;
    return (_jsxs("li", { className: "rounded-xl border border-border/60 bg-muted/20 px-3 py-2 space-y-2", children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap", children: [_jsx(Terminal, { className: "size-3.5 text-primary shrink-0" }), _jsx("span", { className: "text-[12px] font-mono font-semibold break-all", children: call.name ?? "name not reported" }), conflicted ? (_jsx(Badge, { tone: "amber", children: "status conflicts with its own output" })) : (_jsx(Badge, { tone: view.state === "success" ? "green" : view.isFailure ? "red" : "gray", children: view.state === "not-reported" ? "no result reported" : view.label })), call.caller && _jsx("span", { className: "text-[10px] font-mono text-muted-foreground", children: call.caller }), _jsxs("span", { className: "ml-auto text-[10px] font-mono text-muted-foreground", children: [call.callSeq !== null ? `called at seq ${call.callSeq}` : "call sequence not reported", call.callAt ? ` · ${shortTime(call.callAt)}` : ""] })] }), _jsxs("div", { className: "text-[10px] text-muted-foreground font-mono break-all", children: ["call id: ", call.id ?? "not reported", call.unattributed && " · result row could not be attributed to a call in this run"] }), call.argsText !== null ? (_jsx(Json, { value: call.argsText, label: "arguments", maxChars: 2500 })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground", children: call.args === null ? "No arguments were recorded for this call." : "The recorded arguments could not be read." })), _jsxs("div", { className: "space-y-1", children: [_jsxs("p", { className: "text-[10px] font-semibold text-muted-foreground", children: ["Result", call.resultSeq !== null ? ` · seq ${call.resultSeq}` : "", call.resultAt ? ` · ${shortTime(call.resultAt)}` : "", call.statusVerbatim !== null ? ` · run recorded status "${call.statusVerbatim}"` : ""] }), call.resultText !== null && call.resultText !== "" ? (_jsx("pre", { className: "rounded-lg bg-muted/40 px-2 py-1.5 text-[10px] font-mono whitespace-pre-wrap break-words max-h-72 overflow-y-auto", children: call.resultText.length > 4000
                            ? `${call.resultText.slice(0, 4000)}\n… [+${call.resultText.length - 4000} chars truncated]`
                            : call.resultText })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground", children: call.status === null
                            ? "The run recorded no result for this call. That is not a success and not a failure."
                            : "The result row carries no text content." }))] }), conflicted && (_jsxs("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: ["The run journalled this result as status \u201C", call.statusVerbatim ?? "not reported", "\u201D, but the output it recorded reads as an error", call.shellExitCode !== null ? (_jsxs(_Fragment, { children: [" ", "\u2014 it ends with ", _jsxs("span", { className: "font-mono", children: ["Exit Code: ", call.shellExitCode] }), ", the shell's own failure marker, which every sandbox appends to otherwise ordinary output"] })) : null, ". Both facts are shown; the run journal carries no failure verdict for this call, so none is claimed here."] })), call.artifact !== null && _jsx(Json, { value: call.artifact, label: "artifact recorded on this result", maxChars: 1500 })] }));
}
export function ToolCallsPanel(props) {
    return (_jsx(Panel, { title: `Tool calls${props.error ? "" : ` (${props.calls.length})`}`, icon: _jsx(Boxes, { className: "size-4 text-primary" }), children: props.error ? (_jsx(ErrorBox, { message: `This run's tool calls could not be read, so the list is unavailable rather than empty. (${props.error})` })) : props.calls.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway recorded no tool call for this run. That is the server\u2019s answer, not a failed read." })) : (_jsxs(_Fragment, { children: [_jsx("ul", { className: "space-y-2", children: props.calls.map((call, i) => (_jsx(ToolCallRow, { call: call }, `${call.id ?? "?"}-${i}`))) }), props.unattributedCount > 0 && (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: [props.unattributedCount, " result row", props.unattributedCount === 1 ? "" : "s", " could not be attributed to a call in this run and ", props.unattributedCount === 1 ? "is" : "are", " listed rather than dropped."] }))] })) }));
}
/* ── subagent delegation ───────────────────────────────────────────────────── */
/**
 * The work this run delegated, from the thread's own delegation ledger.
 *
 * The reason this panel exists rather than reading the `subagent.*` events off
 * the run's stream: those events ride `stream_mode: custom` custom chunks, so
 * they are persisted only for a run that streamed that mode. A genuinely
 * successful delegation can therefore record **zero** `subagent.start` /
 * `subagent.step` / `subagent.end` rows on its parent, and a panel that read
 * them would show an empty delegation for a run that really delegated.
 * `ThreadState.delegations` is captured by `DurableContextMiddleware` on every
 * run and tagged with the `run_id` that made it, so it is the ledger that
 * answers the question.
 *
 * The `subagent.*` count is still shown, as a **cross-check**: when the ledger
 * says this run delegated and the event stream says it delegated nothing, that
 * is a fact about the two read paths, and both are printed rather than one
 * quietly standing in for the other.
 */
export function DelegationPanel(props) {
    const count = props.delegations.length;
    return (_jsxs(Panel, { title: props.error || props.ledger === null ? "Subagent delegation" : `Subagent delegation (${count})`, icon: _jsx(Boxes, { className: "size-4 text-primary" }), aside: props.error || props.ledger === null ? null : count === 0 ? (_jsx(Badge, { tone: "gray", children: "none recorded for this run" })) : (_jsxs(Badge, { tone: props.delegations.every((entry) => isTerminalDelegation(entry.status)) ? "gray" : "blue", children: [count, " delegated"] })), children: [props.error ? (_jsx(ErrorBox, { message: `The thread's delegation ledger could not be read, so this run's delegations are unknown rather than none. (${props.error})` })) : props.loading ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the thread\u2019s delegation ledger\u2026" })) : props.ledger === null ? (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["The thread state carried no ", _jsx("span", { className: "font-mono", children: "delegations" }), " channel, so this run\u2019s delegations are unknown. That is not the same as a run that delegated nothing."] })) : count === 0 ? (_jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The thread\u2019s delegation ledger records no delegation tagged with this run\u2019s id. That is the server\u2019s answer, not a failed read." }), props.streamEventCount !== null && props.streamEventCount > 0 ? (_jsxs("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: ["This run\u2019s own event stream does carry ", props.streamEventCount, " subagent event", props.streamEventCount === 1 ? "" : "s", ", none of which the ledger attributes to this run. Both records are shown; neither is treated as the other."] })) : null] })) : (_jsxs("div", { className: "space-y-2", children: [_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Recorded in the thread's delegation ledger and tagged with this run\u2019s id. Delegating work is not the same as that work succeeding \u2014 read each row's own status." }), _jsx("ul", { className: "space-y-1.5", children: props.delegations.map((entry, i) => (_jsxs("li", { className: "rounded-lg bg-muted/30 px-2.5 py-1.5 space-y-1", children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap text-[10px]", children: [_jsx(Badge, { tone: entry.status === "completed"
                                                ? "green"
                                                : entry.status === null
                                                    ? "gray"
                                                    : isTerminalDelegation(entry.status)
                                                        ? "red"
                                                        : "blue", children: entry.status ?? "status not reported" }), entry.subagentType ? (_jsxs("span", { className: "font-mono text-muted-foreground", children: ["via ", entry.subagentType] })) : (_jsx("span", { className: "italic text-muted-foreground", children: "subagent type not reported" })), entry.stopReason && (_jsxs("span", { className: "font-mono text-amber-600 dark:text-amber-400", children: ["stopped: ", entry.stopReason] })), entry.id && _jsx("span", { className: "font-mono text-muted-foreground ml-auto", children: entry.id })] }), _jsx("p", { className: "text-[12px]", children: entry.description ?? "The ledger recorded no description for this delegation." }), entry.resultBrief ? (_jsx("p", { className: "text-[11px] text-muted-foreground whitespace-pre-wrap break-words", children: entry.resultBrief })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground", children: "The ledger recorded no result brief \u2014 that is not a statement that the work succeeded." }))] }, `${entry.id ?? "?"}-${i}`))) }), props.streamEventCount === 0 ? (_jsxs("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: ["This run\u2019s own event stream recorded ", _jsx("span", { className: "font-mono", children: "0" }), " subagent events even though the ledger records ", count, " delegation", count === 1 ? "" : "s", " for it. That is expected when the run was not streamed with the", " ", _jsx("span", { className: "font-mono", children: "custom" }), " mode those events ride on \u2014 the ledger is the record of the delegation; the event stream is only a step feed."] })) : null, props.streamEventCount !== null && props.streamEventCount > 0 ? (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["This run's event stream also carried ", props.streamEventCount, " subagent event", props.streamEventCount === 1 ? "" : "s", "; they are listed under the event timeline below."] })) : null] })), props.unattributed > 0 ? (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: [props.unattributed, " ledger entr", props.unattributed === 1 ? "y carries" : "ies carry", " no", " ", _jsx("span", { className: "font-mono", children: "run_id" }), " (history written before the tag existed) and", " ", props.unattributed === 1 ? "is" : "are", " therefore not attributed to this run."] })) : null] }));
}
/* ── workspace + delivery ─────────────────────────────────────────────────── */
export function WorkspacePanel(props) {
    const changes = props.changes;
    return (_jsx(Panel, { title: "Workspace changes", icon: _jsx(FileDiff, { className: "size-4 text-primary" }), aside: props.error || !changes ? null : changes.available === false ? (_jsx(Badge, { tone: "amber", children: "not available for this run" })) : (_jsxs(Badge, { tone: "gray", children: [changes.files.length, " file", changes.files.length === 1 ? "" : "s"] })), children: props.error ? (_jsx(ErrorBox, { message: `The workspace-change report could not be read, so changes are unknown rather than none. (${props.error})` })) : !changes ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the run\u2019s workspace comparison\u2026" })) : changes.available === false ? (_jsx("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: "The Gateway reports that it could not compare this run\u2019s workspace snapshots. The counts it sends with that answer are not a measurement, so nothing is claimed about the files this run touched." })) : changes.summary === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway sent a comparison with no summary object, so its totals are unknown." })) : (_jsxs(_Fragment, { children: [_jsxs("div", { className: "grid grid-cols-3 lg:grid-cols-6 gap-2", children: [_jsx(Measured, { label: "files created", value: measured(changes.summary.created), title: "files the Gateway's before/after comparison reported as created" }), _jsx(Measured, { label: "files modified", value: measured(changes.summary.modified), title: "files the Gateway's before/after comparison reported as modified" }), _jsx(Measured, { label: "files deleted", value: measured(changes.summary.deleted), title: "files the Gateway's before/after comparison reported as deleted" }), _jsx(Measured, { label: "symlinks created", value: measured(changes.summary.symlinkCreated), title: "symlinks the Gateway's before/after comparison reported as created" }), _jsx(Measured, { label: "lines added", value: measured(changes.summary.additions), title: "diff lines added across this run's changed files" }), _jsx(Measured, { label: "lines removed", value: measured(changes.summary.deletions), title: "diff lines removed across this run's changed files" })] }), changes.summary.truncated === true && (_jsx("p", { className: "text-[11px] text-amber-600 dark:text-amber-400", children: "The Gateway truncated this summary." })), changes.files.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway compared this run\u2019s snapshots and recorded no file changes." })) : (_jsx("ul", { className: "space-y-1.5", children: changes.files.map((file, i) => (_jsxs("li", { className: "rounded-lg bg-muted/30 px-2.5 py-1.5 space-y-1", children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap text-[10px]", children: [_jsx(Badge, { tone: "gray", children: file.status ?? "status not reported" }), _jsx("span", { className: "font-mono break-all", children: file.path ?? "path not reported" }), file.root && _jsx("span", { className: "font-mono text-muted-foreground", children: file.root }), file.sizeAfter !== null && (_jsxs("span", { className: "font-mono text-muted-foreground ml-auto", children: [file.sizeAfter, " bytes after"] }))] }), file.diff !== null ? (_jsx("pre", { className: "rounded bg-muted/40 px-2 py-1 text-[10px] font-mono whitespace-pre-wrap break-words max-h-56 overflow-y-auto", children: file.diff.length > 3000 ? `${file.diff.slice(0, 3000)}\n… [+${file.diff.length - 3000} chars truncated]` : file.diff })) : (_jsx("p", { className: "text-[10px] italic text-muted-foreground", children: file.diffUnavailableReason
                                    ? `No diff: the Gateway recorded "${file.diffUnavailableReason}".`
                                    : "The Gateway recorded no diff for this file." }))] }, `${file.path ?? "?"}-${i}`))) }))] })) }));
}
export function DeliveryPanel(props) {
    const receipt = props.receipt;
    return (_jsx(Panel, { title: "Delivered artifacts", icon: _jsx(Package, { className: "size-4 text-primary" }), children: props.timelineError ? (_jsx(ErrorBox, { message: `The run's delivery receipt lives on its event stream, which could not be read. (${props.timelineError})` })) : (_jsxs(_Fragment, { children: [receipt === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway recorded no delivery event for this run. Whether files were delivered is not claimed here." })) : (_jsxs("div", { className: "space-y-2", children: [_jsxs("div", { className: "grid grid-cols-2 lg:grid-cols-4 gap-2", children: [_jsx(Measured, { label: "files presented", value: measured(receipt.presented), title: "paths this run's own delivery receipt listed as presented" }), _jsx(Measured, { label: "delivery stage", value: receipt.stage, title: "run.delivery content.stage, verbatim" }), _jsx(Measured, { label: "delivery requirement satisfied", value: receipt.satisfied === null ? null : receipt.satisfied ? "yes" : "no", title: "whether the presented paths covered the produced paths \u2014 not whether the answer was right" }), _jsx(Measured, { label: "how that check was made", value: receipt.verificationSource, title: "run.delivery verification.source, verbatim \u2014 the method, not a verdict on the run" })] }), _jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["This is a delivery receipt, not a verdict on the answer and not a verification of the run. The Gateway compared the presented files against ", receipt.requirement ?? "an unreported requirement", "."] }), receipt.paths.length > 0 ? (_jsx("ul", { className: "space-y-1", children: receipt.paths.map((path) => (_jsxs("li", { className: "rounded-lg bg-muted/30 px-2 py-1.5 text-[11px] font-mono break-all flex items-center gap-2", children: [_jsx(Package, { className: "size-3 text-primary shrink-0" }), path, receipt.byTool && Object.entries(receipt.byTool).some(([, paths]) => paths.includes(path)) && (_jsxs("span", { className: "ml-auto text-[10px] text-muted-foreground", children: ["via ", Object.entries(receipt.byTool).find(([, paths]) => paths.includes(path))?.[0]] }))] }, path))) })) : (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The receipt lists no delivered path." }))] })), _jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "Archive manifest" }), props.error ? (_jsxs("p", { className: "text-[11px] text-destructive", children: ["The archive manifest could not be read: ", props.error] })) : props.manifest === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the archive manifest\u2026" })) : (_jsx("p", { className: "text-[11px] text-muted-foreground", children: props.manifest.fileCount === null
                                ? "The Gateway sent a manifest with no file count."
                                : `The archive endpoint will package ${props.manifest.fileCount} file${props.manifest.fileCount === 1 ? "" : "s"} for this run.` }))] }), _jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "Artifacts recorded on tool results" }), props.artifacts.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "No tool result in this run carried an artifact." })) : (props.artifacts.map((artifact, i) => (_jsx(Json, { value: artifact.artifact, label: `artifact from ${artifact.toolName ?? "an unnamed tool"}`, maxChars: 1200 }, i))))] })] })) }));
}
/* ── tokens ───────────────────────────────────────────────────────────────── */
export function TokenPanel(props) {
    const { record } = props;
    const usage = props.usage;
    // `formatTokenCount` abbreviates ("52.9k"), so every tile names the exact
    // figure in its tooltip: an abbreviated number with no unit beside it is the
    // one header stat an operator cannot check against a bill.
    const tokens = (value, what) => value === null ? null : formatTokenCount(value);
    return (_jsxs(Panel, { title: "Tokens and model", icon: _jsx(Coins, { className: "size-4 text-primary" }), children: [_jsxs("div", { className: "grid grid-cols-2 lg:grid-cols-4 gap-2", children: [_jsx(Measured, { label: "total tokens this run", value: tokens(record.total_tokens, "total"), title: record.total_tokens === null
                            ? "the Gateway reported no total for this run"
                            : `${record.total_tokens} tokens, as reported on this run's record` }), _jsx(Measured, { label: "input tokens", value: tokens(record.total_input_tokens, "input"), title: record.total_input_tokens === null
                            ? "the Gateway reported no input count for this run"
                            : `${record.total_input_tokens} tokens read across this run` }), _jsx(Measured, { label: "output tokens", value: tokens(record.total_output_tokens, "output"), title: record.total_output_tokens === null
                            ? "the Gateway reported no output count for this run"
                            : `${record.total_output_tokens} tokens written across this run` }), _jsx(Measured, { label: "model calls made", value: record.llm_call_count === null ? null : String(record.llm_call_count), title: "llm_call_count \u2014 how many model responses this run recorded, not a token figure" }), _jsx(Measured, { label: "lead agent tokens", value: tokens(record.lead_agent_tokens, "lead"), title: record.lead_agent_tokens === null
                            ? "the Gateway attributed no tokens to the lead agent"
                            : `${record.lead_agent_tokens} tokens attributed to the lead agent` }), _jsx(Measured, { label: "subagent tokens", value: tokens(record.subagent_tokens, "subagent"), title: record.subagent_tokens === null
                            ? "the Gateway attributed no tokens to subagents"
                            : `${record.subagent_tokens} tokens attributed to delegated subagents — zero here does not mean the run delegated nothing` }), _jsx(Measured, { label: "middleware tokens", value: tokens(record.middleware_tokens, "middleware"), title: record.middleware_tokens === null
                            ? "the Gateway attributed no tokens to middleware"
                            : `${record.middleware_tokens} tokens spent on middleware model calls` }), _jsx(Measured, { label: "messages recorded", value: measured(record.message_count), title: "message_count on the run record \u2014 the Gateway's own count, not this client's" })] }), _jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "Per-model split" }), _jsxs("p", { className: "text-[10px] text-muted-foreground", children: ["These keys are the names the ", _jsx("span", { className: "font-mono", children: "provider" }), " reported for each model call (", record.model ? `a run configured with ${record.model} may still have been served by these` : "not the configured alias", "), so this is where a run's spend is actually attributable."] }), record.token_usage_by_model === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "This run reported no per-model token split. That is not zero tokens." })) : (_jsx("ul", { className: "space-y-1", children: record.token_usage_by_model.map((row) => (_jsxs("li", { className: "rounded-lg bg-muted/30 px-2 py-1.5 text-[11px] font-mono flex items-center gap-2 flex-wrap", title: `${row.model}: ${row.input ?? "not reported"} in, ${row.output ?? "not reported"} out, ${row.total ?? "not reported"} total — the provider-reported model name and its token counts`, children: [_jsx("span", { className: "font-semibold break-all", children: row.model }), _jsxs("span", { className: "text-muted-foreground", children: [row.input === null ? "input not reported" : `${formatTokenCount(row.input)} in`, " /", " ", row.output === null ? "output not reported" : `${formatTokenCount(row.output)} out`] }), row.total !== null && _jsxs("span", { className: "text-muted-foreground", children: ["\u00B7 ", formatTokenCount(row.total), " total"] })] }, row.model))) }))] }), _jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[11px] font-semibold", children: "Thread context (whole conversation, not this run)" }), props.error ? (_jsxs("p", { className: "text-[11px] text-destructive", children: ["The thread\u2019s token usage could not be read: ", props.error] })) : usage === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the thread\u2019s token usage\u2026" })) : (_jsxs("div", { className: "grid grid-cols-2 lg:grid-cols-4 gap-2", children: [_jsx(Measured, { label: "thread tokens (all runs)", value: tokens(usage.totalTokens, "thread"), title: usage.totalTokens === null
                                    ? "the Gateway reported no thread total"
                                    : `${usage.totalTokens} tokens across every run in this conversation, not this run alone` }), _jsx(Measured, { label: "runs counted", value: measured(usage.totalRuns), title: "runs the Gateway included in the thread total above" }), _jsx(Measured, { label: "context tokens in use", value: usage.contextUsage === null ? null : formatTokenCount(usage.contextUsage.tokenCount), title: usage.contextUsage?.tokenCount === null || usage.contextUsage === null
                                    ? "the Gateway reported no context measurement"
                                    : `${usage.contextUsage.tokenCount} tokens currently in the model's context` }), _jsx(Measured, { label: "of the context window", value: usage.contextUsage === null || usage.contextUsage.percentage === null
                                    ? null
                                    : formatPercentage(usage.contextUsage.percentage), title: usage.contextUsage === null || usage.contextUsage.percentage === null
                                    ? "the Gateway reported no occupancy percentage"
                                    : `${usage.contextUsage.percentage}% of the window, computed by the Gateway` })] })), usage?.contextUsage && usage.contextUsage.maxContextTokens !== null && (_jsxs("p", { className: "text-[10px] text-muted-foreground font-mono", children: ["context window ", formatTokenCount(usage.contextUsage.maxContextTokens), " tokens"] })), usage?.contextUsage && usage.contextUsage.pressure === null && (_jsx("p", { className: "text-[10px] text-muted-foreground", children: "context pressure not reported by this Gateway (no `context_window` policy)" })), usage?.contextUsage?.pressure && (_jsxs("p", { className: "text-[10px] text-muted-foreground", children: ["pressure", " ", _jsx("span", { className: pressureToneClass(usage.contextUsage.pressure.band), children: bandLabel(usage.contextUsage.pressure.band) }), usage.contextUsage.pressure.headroomTokens !== null && ` · ${formatTokenCount(usage.contextUsage.pressure.headroomTokens)} headroom`, usage.contextUsage.pressure.reason && ` · ${usage.contextUsage.pressure.reason}`] }))] })] }));
}
/* ── the run picker ───────────────────────────────────────────────────────── */
/**
 * The loaded runs, narrowed by the filter box.
 *
 * The filter is a view over the rows already in state — it issues no request —
 * so the header still describes the *list* (the newest page only, or a complete
 * walk) and never implies the filtered view is a new answer from the Gateway.
 */
function RunPicker(props) {
    const filter = applyRunFilter(props.runs, props.query);
    return (_jsxs("div", { className: "space-y-1.5", children: [_jsxs("p", { className: "text-[11px] font-semibold flex items-center gap-1.5", children: [_jsx(History, { className: "size-3.5 text-primary" }), " Runs in this conversation", _jsxs("span", { className: "font-normal text-muted-foreground", children: ["(", props.complete ? "the Gateway reported no further pages" : "the newest page only", ")"] })] }), _jsxs("div", { className: "relative", children: [_jsx(Search, { className: "size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground pointer-events-none" }), _jsx("input", { type: "text", value: props.query, onChange: (event) => props.onQueryChange(event.target.value), placeholder: "Filter these runs", "aria-label": "Filter the loaded runs", title: "Narrows the runs already loaded, with no new request. Matches a run's id, status, model or recorded error.", className: `${inputCls} pl-8` })] }), filter.filtered ? (_jsxs("p", { className: "text-[10px] text-muted-foreground", children: [filter.runs.length, " of ", props.runs.length, " loaded run", props.runs.length === 1 ? "" : "s", " match the filter."] })) : null, filter.filtered && filter.runs.length === 0 ? (
            // The two empty states are different sentences. This one is about the
            // query; the "the Gateway reported no runs" line above the picker is
            // about the server, and the filter must never borrow its wording.
            _jsx("p", { className: "text-[11px] text-muted-foreground", children: props.runs.length === 0
                    ? "The filter returned no run."
                    : `No loaded run matches this filter. The Gateway reported ${props.runs.length} run${props.runs.length === 1 ? "" : "s"} for this conversation, so the conversation is not empty.` })) : (_jsx("ul", { className: "space-y-1.5 max-h-[32rem] overflow-y-auto pr-1", children: filter.runs.map((run) => {
                    const selected = run.run_id !== null && run.run_id === props.selectedRunId;
                    return (_jsx("li", { children: _jsxs("button", { type: "button", onClick: () => run.run_id && props.onSelect(run.run_id), disabled: run.run_id === null, className: `w-full text-left rounded-xl border px-2.5 py-2 transition-colors ${selected ? "border-primary ring-1 ring-primary/30 bg-card" : "border-border/60 hover:border-primary/40 bg-card"} ${run.run_id === null ? "opacity-50 cursor-not-allowed" : ""}`, children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap", children: [_jsx(Badge, { tone: statusTone(run.status), children: run.status ?? "status not reported" }), _jsx("span", { className: "text-[10px] font-mono text-muted-foreground break-all", children: run.run_id ?? "run id not reported" }), isActive(run.status) && _jsx(Badge, { tone: "blue", children: "still active" }), _jsx("span", { className: "ml-auto text-[10px] text-muted-foreground", title: stamp(run.created_at), children: shortTime(run.created_at) })] }), _jsxs("div", { className: "text-[10px] text-muted-foreground mt-1 font-mono truncate", children: [run.model ?? "model not reported", " \u00B7", " ", run.total_tokens === null ? "tokens not reported" : `${formatTokenCount(run.total_tokens)} tokens`] }), run.error && _jsx("div", { className: "text-[10px] text-destructive mt-0.5 line-clamp-2", children: run.error })] }) }, run.run_id ?? `${run.created_at ?? "?"}-${Math.random()}`));
                }) })), props.onLoadOlder ? (_jsxs("div", { className: "pt-1", children: [_jsxs(Btn, { variant: "ghost", onClick: props.onLoadOlder, disabled: props.loadingOlder || !props.canLoadOlder, children: [_jsx(RefreshCw, { className: `size-3.5 ${props.loadingOlder ? "animate-spin" : ""}` }), props.loadingOlder ? "Loading older runs…" : "Load older runs"] }), _jsx("p", { className: "text-[10px] text-muted-foreground mt-1", children: props.complete
                            ? "The Gateway reported no earlier run for this conversation."
                            : props.canLoadOlder
                                ? "This list stopped at the read's own cap. Loading more asks the Gateway for the next keyset page."
                                : "The oldest loaded run has no cursor to page from, so an earlier page cannot be requested." }), props.loadOlderError ? (_jsxs("p", { className: "text-[10px] text-destructive mt-1", children: ["Could not load older runs: ", props.loadOlderError] })) : null] })) : null] }));
}
/* ── the permalink ─────────────────────────────────────────────────────────── */
/**
 * The control that copies a link to the selected run.
 *
 * The link is a *view* of one run's recorded state, not a claim about it: the
 * label and the title say "this run" and never "verified", because the Gateway
 * records no verification verdict for a chat run. The copy reports what
 * happened — a write that never landed is stated in words, and the button is
 * disabled for the duration so a double-click cannot start a second write.
 */
function RunLinkControl(props) {
    return (_jsxs("div", { className: "space-y-1", children: [_jsxs(Btn, { variant: "ghost", onClick: props.onCopy, disabled: props.copying, title: `Copies a link that reopens the run inspector on run ${props.runId} in this conversation, showing what the Gateway recorded for it.`, children: [_jsx(Link2, { className: "size-3.5" }), " ", props.copying ? "Copying…" : "Copy link to this run"] }), props.notice ? (_jsxs("p", { className: `text-[11px] flex items-center gap-1.5 ${props.notice.copied ? "text-emerald-700 dark:text-emerald-400" : "text-destructive"}`, children: [props.notice.copied ? _jsx(Check, { className: "size-3" }) : _jsx(AlertTriangle, { className: "size-3" }), props.notice.message] })) : null] }));
}
/* ── the view (pure) ──────────────────────────────────────────────────────── */
function RunVerificationPanel(props) {
    const [rechecking, setRechecking] = useState(false);
    const [recheckError, setRecheckError] = useState(null);
    const recheckingRef = useRef(false);
    const verification = props.verification;
    const tone = verification?.status === "verified" ? "green" : verification?.status === "failed" ? "red" : "amber";
    const recheck = async () => {
        if (recheckingRef.current)
            return;
        recheckingRef.current = true;
        setRechecking(true);
        setRecheckError(null);
        try {
            await props.onRecheck();
        }
        catch (error) {
            setRecheckError(errMsg(error));
        }
        finally {
            recheckingRef.current = false;
            setRechecking(false);
        }
    };
    return (_jsxs("section", { "aria-label": "Acceptance verification", className: "rounded-2xl border border-border/60 bg-card p-4", children: [_jsxs("div", { className: "flex items-center justify-between gap-3", children: [_jsx("h4", { className: "text-sm font-semibold", children: "Acceptance verification" }), _jsxs("div", { className: "flex items-center gap-2", children: [verification?.status ? _jsx(Badge, { tone: tone, children: verification.status }) : null, props.canRecheck ? _jsxs(Btn, { variant: "ghost", onClick: () => void recheck(), disabled: rechecking, children: [_jsx(RefreshCw, { className: `size-3.5 ${rechecking ? "animate-spin" : ""}` }), rechecking ? "Rechecking…" : "Recheck evidence"] }) : null] })] }), props.error ? (_jsxs("p", { className: "mt-2 text-xs text-red-600 dark:text-red-400", children: ["Verification could not be read: ", props.error] })) : !verification ? (_jsx("p", { className: "mt-2 text-xs text-muted-foreground", children: "Reading measured acceptance evidence\u2026" })) : (_jsxs(_Fragment, { children: [verification.reason ? _jsx("p", { className: "mt-2 text-xs text-muted-foreground", children: verification.reason }) : null, verification.evaluator ? _jsxs("p", { className: "mt-1 text-[11px] text-muted-foreground", children: ["Measured by ", verification.evaluator, "; run success alone is not acceptance evidence."] }) : null, verification.criteria?.length ? (_jsx("ul", { className: "mt-3 space-y-2", children: verification.criteria.map((criterion, index) => (_jsxs("li", { className: "rounded-lg border border-border/50 p-2", children: [_jsx("p", { className: "text-xs font-medium", children: criterion.criterion ?? "Criterion not reported" }), _jsxs("p", { className: "mt-1 text-[11px] text-muted-foreground", children: [criterion.verdict ?? "unverified", criterion.evaluated === false ? " · no measurement" : ""] }), criterion.evidence ? _jsx("p", { className: "mt-1 break-words text-[11px] text-muted-foreground", children: criterion.evidence }) : null] }, `${criterion.criterion ?? "criterion"}-${index}`))) })) : null, recheckError ? _jsxs("p", { role: "alert", className: "mt-2 text-xs text-red-600 dark:text-red-400", children: ["Recheck failed: ", recheckError] }) : null, verification.history.length > 0 ? (_jsxs("div", { className: "mt-3 border-t border-border/50 pt-3", children: [_jsxs("p", { className: "text-[11px] font-medium text-muted-foreground", children: ["Measurement history \u00B7 ", verification.historyComplete === false ? `latest ${verification.history.length} of at least ${verification.historyCount ?? verification.history.length}` : verification.historyCount ?? verification.history.length] }), _jsx("ol", { className: "mt-2 space-y-1.5", children: verification.history.map((attempt, index) => (_jsxs("li", { className: "flex flex-wrap items-center gap-x-2 text-[11px] text-muted-foreground", children: [_jsx("span", { className: "font-medium", children: attempt.status ?? "unreported" }), _jsx("span", { children: attempt.measuredAt ? absoluteStamp(attempt.measuredAt) : index === 0 ? "Initial measurement" : "Time not reported" }), attempt.reason ? _jsxs("span", { className: "break-words", children: ["\u00B7 ", attempt.reason] }) : null] }, attempt.attemptId ?? `initial-${index}`))) })] })) : null] }))] }));
}
/**
 * The whole inspector, as a pure function of one read.
 *
 * Exported separately from the container so the honesty rules can be asserted
 * against real rendered markup with real client output, not against source.
 */
export function RunInspectorView(props) {
    const { state } = props;
    const calls = useMemo(() => (state.transcript ? toolCallsFrom(state.transcript) : { calls: [], unattributedCount: 0 }), [state.transcript]);
    const delivery = useMemo(() => (state.timeline ? deliveryFrom(state.timeline) : null), [state.timeline]);
    const artifacts = useMemo(() => artifactsFrom(calls.calls), [calls.calls]);
    // The serving model is a property of the run's *responses*, not of the run
    // record, so it is derived here where the transcript is in hand.
    const serving = useMemo(() => servingModelsFrom(state.transcript, state.record?.model ?? null), [state.transcript, state.record?.model]);
    // The coded failure lives on the run's own `run.error` event.
    const failure = useMemo(() => runFailureFrom(state.timeline), [state.timeline]);
    // The delegation ledger is thread-wide; the `run_id` tag is what makes a row
    // this run's. Untagged rows are counted, never folded in.
    const { delegations, unattributed } = useMemo(() => delegationsForRun(state.delegations, state.selectedRunId), [state.delegations, state.selectedRunId]);
    // The subagent events this run's own stream carried, as a cross-check on the
    // ledger. `null` while the stream is unread, so "0" never stands for "not
    // looked at".
    const subagentStreamCount = useMemo(() => (state.timeline ? state.timeline.events.filter((event) => event.eventType.startsWith("subagent.")).length : null), [state.timeline]);
    // A permalink may name a run outside the page we loaded. That is disclosed
    // rather than hidden, and the panels still read that run directly.
    const outsideLoadedPage = state.selectedRunId !== null &&
        state.runs.length > 0 &&
        !state.runs.some((run) => run.run_id === state.selectedRunId);
    return (_jsxs("div", { className: "grid grid-cols-1 xl:grid-cols-[minmax(0,20rem)_minmax(0,1fr)] gap-4", children: [props.state.showPicker && (_jsx("div", { className: "rounded-2xl border border-border/60 bg-card p-3", children: state.runsError ? (_jsx(ErrorBox, { message: `This conversation's run list could not be read, so no run can be selected. (${state.runsError})`, onRetry: props.onReload })) : state.runs.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway reported no runs for this conversation. That is its answer, not a failed read." })) : (_jsx(RunPicker, { runs: state.runs, complete: state.runsComplete, selectedRunId: state.selectedRunId, onSelect: props.onSelect, query: state.runFilter, onQueryChange: props.onQueryChange, onLoadOlder: props.onLoadOlder, loadingOlder: state.loadingOlderRuns, loadOlderError: state.olderRunsError, canLoadOlder: props.canLoadOlder })) })), _jsx("div", { className: "space-y-4 min-w-0", children: !state.selectedRunId ? (_jsx(EmptyState, { title: "Select a run", hint: "Pick a run to read its prompt, tool calls, events, files and tokens." })) : state.loadingRun && state.record === null ? (_jsx(SkeletonList, { rows: 4 })) : state.record === null && state.errors.record ? (_jsx(ErrorBox, { message: `This run's record could not be read, so its status, error and model are unknown. (${state.errors.record})`, onRetry: props.onReload })) : state.record === null ? (_jsx(SkeletonList, { rows: 4 })) : (_jsxs(_Fragment, { children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap", children: [_jsx("h3", { className: "text-sm font-semibold font-mono break-all", children: state.selectedRunId }), state.loadingRun && (_jsxs("span", { className: "text-[10px] text-muted-foreground flex items-center gap-1", children: [_jsx(RefreshCw, { className: "size-3 animate-spin" }), " reloading"] }))] }), _jsx(RunLinkControl, { runId: state.selectedRunId, copying: state.copyingLink, notice: state.linkNotice, onCopy: props.onCopyLink }), outsideLoadedPage && (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "This run is not in the page of runs loaded above, so the panels read it from the Gateway directly. Each one reports its own answer, including if that answer is a refusal." })), state.selectionNote ? (_jsx("p", { className: "text-[11px] text-amber-700 dark:text-amber-400", children: state.selectionNote })) : null, _jsx(RunStatusPanel, { record: state.record, error: state.errors.record ?? null, serving: serving, failure: failure }), _jsx(RunVerificationPanel, { verification: state.verification, error: state.errors.verification ?? null, canRecheck: isTerminalSuccess(state.record.status) &&
                                state.verification != null &&
                                state.verification.status !== "not_requested", onRecheck: props.onRecheckVerification }), _jsx(ConversationPanel, { record: state.record, transcript: state.transcript, error: state.errors.transcript ?? null }), _jsx(ToolCallsPanel, { calls: calls.calls, unattributedCount: calls.unattributedCount, error: state.errors.transcript ?? null }), _jsx(DelegationPanel, { delegations: delegations, unattributed: unattributed, ledger: state.delegations, streamEventCount: subagentStreamCount, error: state.errors.delegations ?? null, loading: state.loadingDelegations }), _jsx(RunInspectorTimeline, { timeline: state.timeline, error: state.errors.timeline ?? null }), _jsx(WorkspacePanel, { changes: state.workspace, error: state.errors.workspace ?? null }), _jsx(DeliveryPanel, { receipt: delivery, manifest: state.manifest, artifacts: artifacts, timelineError: state.errors.timeline ?? null, error: state.errors.manifest ?? null }), _jsx(TokenPanel, { record: state.record, usage: state.usage, error: state.errors.usage ?? null })] })) })] }));
}
/* ── the container ────────────────────────────────────────────────────────── */
const EMPTY_STATE = {
    threadId: "",
    runs: [],
    runsComplete: false,
    runsError: null,
    selectedRunId: null,
    record: null,
    verification: null,
    transcript: null,
    timeline: null,
    workspace: null,
    usage: null,
    manifest: null,
    delegations: null,
    loadingDelegations: false,
    errors: {},
    loadingRun: false,
    showPicker: true,
    runFilter: "",
    copyingLink: false,
    linkNotice: null,
    selectionNote: null,
    loadingOlderRuns: false,
    olderRunsError: null,
};
/** The run a permalink in the address bar names, or `null` if it names none. */
function linkedRun() {
    if (typeof window === "undefined")
        return null;
    return parseRunInspectorHash(window.location.hash);
}
/**
 * Put the open run in the address bar, so the URL and the view agree.
 *
 * `replaceState`, never `pushState`: a selection is not a navigation, and it
 * must not put a back-button entry behind every run the operator looks at.
 */
function writeLinkedRun(threadId, runId) {
    if (typeof window === "undefined")
        return;
    const hash = runInspectorHash(threadId, runId);
    if (window.location.hash === hash)
        return;
    window.history.replaceState(null, "", hash);
}
/**
 * One run's full story, read from the Gateway.
 *
 * The six run-scoped reads are issued independently and settled independently,
 * so a 429 on the event stream degrades exactly one panel with the server's
 * own reason instead of blanking the inspector or — worse — rendering the
 * missing panels as empty successes. Every control disables itself while its
 * request is in flight, so a double-click cannot start two reads of the same run.
 */
export function RunInspectorSection(props) {
    const showPicker = props.showPicker ?? true;
    const [state, setState] = useState({ ...EMPTY_STATE, showPicker });
    const [reloadKey, setReloadKey] = useState(0);
    // A slow read for a run the user already left must not repaint the new one.
    const generation = useRef(0);
    // A synchronous lock for the copy: the control only disables on the next
    // render, and a second click before that render must not start a second write.
    const copying = useRef(false);
    /** Synchronous lock so a double-click cannot start a second page read. */
    const loadingOlder = useRef(false);
    useEffect(() => {
        setState((prev) => ({ ...EMPTY_STATE, showPicker, threadId: props.threadId ?? "" }));
        if (!props.threadId)
            return;
        const token = ++generation.current;
        let cancelled = false;
        void (async () => {
            try {
                const list = await fetchRecentRuns(props.threadId);
                if (cancelled || generation.current !== token)
                    return;
                // A permalink survives a reload, so the run it names is opened here
                // instead of the newest one. A link for a *different* conversation
                // names no run in this one, so it is not opened and not hidden either.
                const link = linkedRun();
                const note = link && link.threadId !== props.threadId
                    ? `The link in the address bar names conversation ${link.threadId}, not the one open here, so its run was not opened.`
                    : null;
                const host = props.runId ?? null;
                const fromLink = link && link.threadId === props.threadId ? link.runId : null;
                const hostRun = host !== null && list.runs.some((run) => run.run_id === host) ? host : null;
                // Honoured as written: a linked run outside the loaded page is still
                // selected, and the panels below read it from the Gateway directly.
                const first = hostRun ?? fromLink ?? list.runs[0]?.run_id ?? null;
                setState((prev) => ({
                    ...prev,
                    runs: list.runs,
                    runsComplete: list.complete,
                    selectedRunId: first,
                    selectionNote: note,
                }));
            }
            catch (e) {
                if (cancelled || generation.current !== token)
                    return;
                setState((prev) => ({ ...prev, runs: [], runsError: errMsg(e) }));
            }
        })();
        return () => {
            cancelled = true;
        };
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [props.threadId, reloadKey]);
    const runId = state.selectedRunId;
    useEffect(() => {
        if (!props.threadId || !runId)
            return;
        const token = ++generation.current;
        let cancelled = false;
        setState((prev) => ({ ...prev, loadingRun: true, loadingDelegations: true, errors: {} }));
        const read = async (key, call) => {
            try {
                return [key, await call(), null];
            }
            catch (e) {
                return [key, null, errMsg(e)];
            }
        };
        void (async () => {
            const results = await Promise.all([
                read("record", () => fetchRunRecord(props.threadId, runId)),
                read("verification", () => fetchRunVerification(props.threadId, runId)),
                read("transcript", () => fetchRunTranscript(props.threadId, runId)),
                read("timeline", () => fetchRunTimeline(props.threadId, runId)),
                read("workspace", () => fetchWorkspaceChangesForRun(props.threadId, runId)),
                read("usage", () => fetchThreadTokenUsage(props.threadId)),
                read("manifest", () => fetchArtifactArchiveManifest(props.threadId, runId)),
                // The ledger is thread-wide, so it is re-read with the rest of the run
                // rather than cached across selections: a later run in the same
                // conversation delegates into the same channel, and a stale ledger would
                // report "no delegations" for a run that made one.
                read("delegations", () => fetchThreadDelegations(props.threadId)),
            ]);
            if (cancelled || generation.current !== token)
                return;
            const errors = {};
            const patch = { loadingRun: false, loadingDelegations: false };
            for (const [key, value, error] of results) {
                if (error !== null) {
                    errors[key] = error;
                    continue;
                }
                if (key === "record")
                    patch.record = value;
                if (key === "verification")
                    patch.verification = value;
                if (key === "transcript")
                    patch.transcript = value;
                if (key === "timeline")
                    patch.timeline = value;
                if (key === "workspace")
                    patch.workspace = value;
                if (key === "usage")
                    patch.usage = value;
                if (key === "manifest")
                    patch.manifest = value;
                if (key === "delegations")
                    patch.delegations = value;
            }
            setState((prev) => ({ ...prev, ...patch, errors }));
        })();
        return () => {
            cancelled = true;
        };
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [props.threadId, runId, reloadKey]);
    const onSelect = useCallback((next) => {
        if (props.threadId)
            writeLinkedRun(props.threadId, next);
        setState((prev) => ({
            ...prev,
            selectedRunId: next,
            record: null,
            verification: null,
            transcript: null,
            timeline: null,
            workspace: null,
            manifest: null,
            errors: {},
            selectionNote: null,
            linkNotice: null,
        }));
    }, [props.threadId]);
    /** The picker's filter box: local, over the runs already loaded, no request. */
    const onQueryChange = useCallback((runFilter) => {
        setState((prev) => ({ ...prev, runFilter }));
    }, []);
    /**
     * Copy a link that reopens the inspector on exactly this run.
     *
     * The clipboard write is the only thing that produces a "Link copied", and
     * it is only said once the write has actually resolved. A browser with no
     * clipboard, or one that refuses the write, is told in words that nothing
     * was copied — and the address bar is left holding the link, so the copy is
     * still reachable by hand.
     */
    const onCopyLink = useCallback(() => {
        const threadId = props.threadId;
        const runId = state.selectedRunId;
        if (!threadId || !runId || copying.current)
            return;
        copying.current = true;
        setState((prev) => ({ ...prev, copyingLink: true, linkNotice: null }));
        const giveUp = (message) => {
            copying.current = false;
            setState((prev) => ({ ...prev, copyingLink: false, linkNotice: { message, copied: false } }));
        };
        void (async () => {
            const base = typeof window === "undefined"
                ? ""
                : `${window.location.origin}${window.location.pathname}${window.location.search}`;
            const link = runPermalink(base, threadId, runId);
            writeLinkedRun(threadId, runId);
            const clipboard = typeof navigator === "undefined" ? undefined : navigator.clipboard;
            if (!clipboard || typeof clipboard.writeText !== "function") {
                giveUp("This browser gave the page no clipboard to write to, so nothing was copied. The link is in the address bar.");
                return;
            }
            try {
                await clipboard.writeText(link);
                copying.current = false;
                setState((prev) => ({
                    ...prev,
                    copyingLink: false,
                    linkNotice: { message: "Link copied. Opening it reopens the run inspector on this run.", copied: true },
                }));
            }
            catch (e) {
                giveUp(`The browser refused the clipboard write, so nothing was copied. The link is in the address bar. (${errMsg(e)})`);
            }
        })();
    }, [props.threadId, state.selectedRunId]);
    const onReload = useCallback(() => setReloadKey((key) => key + 1), []);
    const onRecheckVerification = useCallback(async () => {
        const threadId = props.threadId;
        const runId = state.selectedRunId;
        if (!threadId || !runId)
            return;
        const verification = await recheckRunVerification(threadId, runId);
        setState((prev) => ({ ...prev, verification, errors: { ...prev.errors, verification: undefined } }));
    }, [props.threadId, state.selectedRunId]);
    /**
     * The keyset cursor for the next, older page.
     *
     * It is the OLDEST row already loaded: `created_at` plus `run_id` is exactly
     * the pair the Gateway hands back as `next_before_*`, so the cursor is the
     * server's own and is not reconstructed from anything the server did not say.
     * Without both fields there is nowhere to page from, and the control says so
     * instead of re-reading the newest page.
     */
    const olderCursor = useMemo(() => {
        let oldest = null;
        for (const run of state.runs) {
            if (run.run_id === null || run.created_at === null)
                continue;
            if (oldest === null || (run.created_at < oldest.created_at))
                oldest = run;
        }
        return oldest ? { createdAt: oldest.created_at, runId: oldest.run_id } : null;
    }, [state.runs]);
    /**
     * Append the next older page of runs.
     *
     * A failed page appends nothing and shows the server's reason: the list the
     * user already has stays exactly as it was, and a failed read is never
     * rendered as "there are no older runs".
     */
    const onLoadOlder = useCallback(() => {
        const threadId = props.threadId;
        if (!threadId || !olderCursor || loadingOlder.current)
            return;
        loadingOlder.current = true;
        setState((prev) => ({ ...prev, loadingOlderRuns: true, olderRunsError: null }));
        void (async () => {
            try {
                const page = await fetchOlderRuns(threadId, olderCursor.createdAt, olderCursor.runId);
                loadingOlder.current = false;
                setState((prev) => ({
                    ...prev,
                    loadingOlderRuns: false,
                    runs: [...prev.runs, ...page.runs],
                    // The server's own `has_more` is the whole story about what follows.
                    runsComplete: page.hasMore === false,
                }));
            }
            catch (e) {
                loadingOlder.current = false;
                setState((prev) => ({ ...prev, loadingOlderRuns: false, olderRunsError: errMsg(e) }));
            }
        })();
    }, [props.threadId, olderCursor]);
    if (!props.threadId) {
        return (_jsx(Section, { title: "Run inspector", hint: "One run, end to end: the prompt, every tool call, the event timeline, the files it changed, and the tokens it spent.", children: _jsx(EmptyState, { title: "No conversation selected", hint: "Start or pick a chat first \u2014 then its runs can be inspected here." }) }));
    }
    return (_jsx(Section, { title: "Run inspector", hint: "One run, end to end: the prompt, every tool call, the event timeline, the files it changed, and the tokens it spent. Everything shown is what the Gateway reported; a measurement it did not make reads as unknown.", actions: _jsxs(_Fragment, { children: [isActive(state.record?.status ?? null) && (_jsxs(Badge, { tone: "blue", children: [_jsx(RefreshCw, { className: "size-3 animate-spin" }), " this run is still active"] })), _jsxs(Btn, { variant: "ghost", onClick: onReload, disabled: state.loadingRun, children: [_jsx(RefreshCw, { className: "size-3.5" }), " ", state.loadingRun ? "Reading…" : "Reload"] })] }), children: _jsx(RunInspectorView, { state: { ...state, showPicker, threadId: props.threadId }, onSelect: onSelect, onReload: onReload, onQueryChange: onQueryChange, onCopyLink: onCopyLink, onRecheckVerification: onRecheckVerification, onLoadOlder: onLoadOlder, canLoadOlder: olderCursor !== null }) }));
}
