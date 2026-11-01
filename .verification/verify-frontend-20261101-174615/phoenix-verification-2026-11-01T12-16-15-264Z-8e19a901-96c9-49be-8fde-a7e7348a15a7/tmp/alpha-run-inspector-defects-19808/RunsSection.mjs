"use client";
import { jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/jsx-runtime.js";
import React, { useEffect, useRef, useState } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/index.js";
import { listThreadRuns, cancelRun, formatTokenCount } from "./runs.mjs";
import { fetchRunMessageCount, fetchWorkspaceChangesForRun, workspaceChangeCount, } from "./runs-inspector.mjs";
import { Section, EmptyState, ErrorBox, Badge, Btn, SkeletonList } from "./ui.mjs";
import { errMsg } from "./http.mjs";
import { absoluteStamp } from "./time.mjs";
import { AlertTriangle, Ban, Check, RefreshCw, FileDiff, MessagesSquare, Cpu } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/lucide-react/dist/esm/lucide-react.js";
import { RunInspectorSection } from "./RunsSectionStubs.mjs";
import { RunReplayControls } from "./RunsSectionStubs.mjs";
import { RunUsagePanel } from "./RunsSectionStubs.mjs";
/**
 * A tone for a run's own status word in the list.
 *
 * A failure is RED, and an unrecognised status is grey. These used to be the
 * same colour: the failure branch returned `undefined`, which the shared
 * `Badge` renders in its muted default — identical to the catch-all `gray` — so
 * a run that had errored and a status from a newer Gateway were
 * indistinguishable in the list an operator scans to find the failure.
 */
export function runListStatusTone(status) {
    if (status === "success" || status === "completed")
        return "green";
    if (status === "running" || status === "pending")
        return "blue";
    if (status === "error" || status === "failed")
        return "red";
    return "gray";
}
/**
 * One run's row, as a pure render of a record the Gateway already returned.
 *
 * Extracted from the container so the honesty rules below can be asserted
 * against real markup rather than against the source of a component whose data
 * only arrives in an effect.
 *
 *  - **A missing creation time says so.** The row used to render `""` — a
 *    blank where a time belongs, which reads as "no delay" rather than "the
 *    Gateway sent no time".
 *  - **A missing token total says so.** `formatTokenCount(null)` is the `—`
 *    glyph, so the row used to print `— tokens` *and* "token totals not
 *    reported" in the same tile: two answers to one question, one of them a
 *    bare dash wearing a unit.
 *  - **The configured model is named as such.** `run.model` is the Alpha model
 *    name the run resolved to, not the provider that answered; saying only
 *    "model" let an operator read it as the latter.
 *  - **The card is a named control.** It carries an `aria-label` naming the run,
 *    its status and when it started, and answers both Enter and Space.
 */
export function RunListCard(props) {
    const r = props.run;
    return (_jsxs("div", { className: `rounded-xl border bg-card p-3 cursor-pointer transition-colors ${props.selected ? "border-primary ring-1 ring-primary/30" : "border-border/60 hover:border-primary/40"}`, onClick: () => props.onSelect(r), role: "button", tabIndex: 0, "aria-pressed": props.selected, "aria-label": `Inspect run ${r.run_id}, status ${r.status}, created ${absoluteStamp(r.created_at) ?? "time not reported"}`, onKeyDown: (e) => {
            if (e.key !== "Enter" && e.key !== " ")
                return;
            // Space would otherwise scroll the page; this control is a button.
            e.preventDefault();
            props.onSelect(r);
        }, children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap", children: [_jsx(Badge, { tone: runListStatusTone(r.status), children: r.status }), _jsxs("span", { className: "text-[11px] font-mono text-muted-foreground", title: r.run_id, children: [r.run_id.slice(0, 12), "\u2026"] }), _jsx("span", { className: "text-[11px] text-muted-foreground ml-auto", title: absoluteStamp(r.created_at) ?? "the Gateway reported no creation time for this run", children: absoluteStamp(r.created_at) ?? "created time not reported" })] }), _jsxs("div", { className: "text-[11px] text-muted-foreground mt-1.5", children: [r.assistant_id || "agent", " \u2022 configured model", " ", _jsx("span", { className: "font-mono", title: "the Alpha model name this run resolved to, not the provider that answered", children: r.model }), r.error && _jsxs("span", { className: "text-destructive", children: [" \u2022 ", r.error.slice(0, 120)] })] }), _jsxs("div", { className: "text-[11px] text-muted-foreground mt-1 flex items-center gap-1.5 flex-wrap", children: [_jsx(Cpu, { className: "size-3 text-primary", "aria-hidden": "true" }), r.total_tokens === null ? (_jsx("span", { className: "italic", children: "token totals not reported by this Gateway" })) : (_jsxs("span", { className: "font-mono", title: `${r.total_tokens} tokens, as reported by the Gateway on this run's record`, children: [formatTokenCount(r.total_tokens), " tokens"] })), r.llm_call_count !== null && (_jsxs("span", { className: "font-mono", title: "how many model responses this run recorded", children: ["\u2022 ", r.llm_call_count, " model calls"] }))] }), (r.status === "running" || r.status === "pending") && (_jsx("div", { className: "mt-2", children: _jsxs(Btn, { variant: "danger", onClick: (e) => {
                        e.stopPropagation();
                        props.onCancel(r);
                    }, disabled: props.cancelling, title: props.cancelling ? "The cancellation request is in flight" : `Ask the Gateway to stop run ${r.run_id}`, children: [_jsx(Ban, { className: "size-3.5" }), " ", props.cancelling ? "Stopping…" : "Stop this run"] }) }))] }));
}
export function RunsSection(props) {
    const [runs, setRuns] = useState([]);
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState(null);
    const [selected, setSelected] = useState(null);
    // The list's own glance summary for the selected run. This is NOT the run's
    // story — that is <RunInspectorSection>'s job — but a failed read here must
    // still never render as "0 messages / 0 file changes", and neither must an
    // *unavailable* comparison.
    const [detail, setDetail] = useState(null);
    const [detailLoading, setDetailLoading] = useState(false);
    const [detailError, setDetailError] = useState(null);
    // The run whose stop request is in flight, so exactly one Stop control is
    // disabled at a time and a second click cannot send a second cancel.
    const [cancelling, setCancelling] = useState(null);
    // What the Gateway actually said about the stop. Rendered in words; never
    // folded into the run's status, which only a re-read can change.
    const [cancelNotice, setCancelNotice] = useState(null);
    // A run claims a generation, exactly as the chat transcript does. Clicking run
    // A and then run B let A's slower `Promise.all` land after B's, which painted
    // A's message and file counts under B's heading — two reads, one
    // confident-looking answer about the wrong run.
    const inspectGeneration = useRef(0);
    const load = async () => {
        if (!props.threadId)
            return;
        setLoading(true);
        setError(null);
        try {
            setRuns(await listThreadRuns(props.threadId));
        }
        catch (e) {
            setError(errMsg(e));
        }
        finally {
            setLoading(false);
        }
    };
    useEffect(() => {
        // Everything below is per-conversation, so it is dropped on a switch rather
        // than carried across: the previous conversation's rows staying on screen
        // under the new one's header is a claim about runs nobody is looking at.
        inspectGeneration.current += 1;
        setSelected(null);
        setRuns([]);
        setDetail(null);
        setDetailError(null);
        setCancelNotice(null);
        setCancelling(null);
        load();
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [props.threadId]);
    const inspect = async (run) => {
        if (!props.threadId)
            return;
        const token = ++inspectGeneration.current;
        setSelected(run);
        setDetailLoading(true);
        setDetailError(null);
        try {
            const [messages, workspace] = await Promise.all([
                fetchRunMessageCount(props.threadId, run.run_id),
                fetchWorkspaceChangesForRun(props.threadId, run.run_id),
            ]);
            if (inspectGeneration.current !== token)
                return;
            setDetail({ messages, workspace });
        }
        catch (e) {
            // A failed detail fetch must never render as real 0/0/empty counts —
            // clear the detail and surface an explicit "failed to load" state.
            if (inspectGeneration.current !== token)
                return;
            setDetail(null);
            setDetailError(errMsg(e));
        }
        finally {
            if (inspectGeneration.current === token)
                setDetailLoading(false);
        }
    };
    /**
     * Ask the Gateway to stop a run, then re-read the list.
     *
     * No optimistic state: the run's status on screen is whatever the Gateway
     * last reported, and only a fresh list read changes it. The control is
     * disabled for the duration — a double-click must not send two cancels — and
     * a refusal is shown in words, never as a run that quietly kept going under a
     * stopped-looking button.
     */
    const onCancel = async (run) => {
        if (!props.threadId || cancelling === run.run_id)
            return;
        if (!window.confirm(`Stop run ${run.run_id.slice(0, 8)}…? The agent will halt safely.`))
            return;
        setCancelling(run.run_id);
        setCancelNotice(null);
        try {
            await cancelRun(props.threadId, run.run_id);
            await load();
            setCancelNotice({
                runId: run.run_id,
                message: `The Gateway accepted the stop request for ${run.run_id.slice(0, 8)}…. Its status above is what the Gateway reported on the re-read that followed.`,
                ok: true,
            });
        }
        catch (e) {
            setCancelNotice({
                runId: run.run_id,
                message: `The Gateway refused to stop ${run.run_id.slice(0, 8)}…: ${errMsg(e)} The run's status is unchanged.`,
                ok: false,
            });
        }
        finally {
            setCancelling(null);
        }
    };
    const statusTone = (s) => runListStatusTone(s);
    /** The honest file-change count, or `null` when the Gateway could not say. */
    const changeCount = detail ? workspaceChangeCount(detail.workspace) : null;
    return (_jsx(Section, { title: "Run history", hint: "Every answer the agent gives is a run. Pick one to see its measured tokens and cost, replay it step by step (including an errors-only view), and the files it changed \u2014 or stop a run that is still going.", actions: _jsxs(Btn, { variant: "ghost", onClick: load, disabled: !props.threadId || loading, title: "Re-read this conversation's run list from the Gateway", children: [_jsx(RefreshCw, { className: `size-3.5 ${loading ? "animate-spin" : ""}` }), " ", loading ? "Refreshing…" : "Refresh"] }), children: !props.threadId ? (_jsx(EmptyState, { title: "No conversation selected", hint: "Start or pick a chat first \u2014 its runs will appear here." })) : loading ? (_jsx(SkeletonList, { rows: 5 })) : error ? (_jsx(ErrorBox, { message: error, onRetry: load })) : runs.length === 0 ? (_jsx(EmptyState, { title: "No runs yet", hint: "Send a message in Chat and each agent response will be listed here." })) : (_jsxs("div", { className: "grid grid-cols-1 lg:grid-cols-2 gap-3", children: [_jsx("div", { className: "space-y-2", children: runs.map((r) => (_jsx(RunListCard, { run: r, selected: selected?.run_id === r.run_id, cancelling: cancelling === r.run_id, onSelect: inspect, onCancel: onCancel }, r.run_id))) }), _jsxs("div", { className: "space-y-3", children: [!selected ? (_jsx(EmptyState, { title: "Select a run", hint: "Click any run on the left to inspect it." })) : (_jsxs(_Fragment, { children: [detailError ? (_jsx(ErrorBox, { message: `Couldn't load this run's detail — messages/file changes are unavailable, not zero. (${detailError})`, onRetry: () => inspect(selected) })) : detailLoading || !detail ? (_jsx(SkeletonList, { rows: 2 })) : (_jsxs("div", { className: "rounded-2xl border border-border/60 bg-card p-4 space-y-2", children: [_jsx("p", { className: "text-[11px] font-semibold text-muted-foreground", children: "At a glance \u2014 the full story is below" }), selected.stop_reason && (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["Stop reason: ", _jsx("span", { className: "font-mono", children: selected.stop_reason })] })), _jsxs("div", { className: "grid grid-cols-2 gap-2", children: [_jsxs("div", { className: "rounded-xl bg-muted/40 p-2.5 text-center", role: "group", "aria-label": detail.messages.partial
                                                        ? `At least ${detail.messages.count} messages: the read stopped at its own cap, so this is a floor, not a total.`
                                                        : `${detail.messages.count} messages recorded by the Gateway for this run.`, title: detail.messages.partial
                                                        ? `At least ${detail.messages.count} messages — this read stopped at its own cap, and the ordered transcript is in the run inspector below.`
                                                        : `${detail.messages.count} messages the Gateway recorded for this run`, children: [_jsx(MessagesSquare, { className: "size-4 mx-auto text-primary", "aria-hidden": "true" }), _jsx("div", { className: "text-sm font-bold mt-1", children: detail.messages.partial ? `${detail.messages.count}+` : detail.messages.count }), _jsxs("div", { className: "text-[10px] text-muted-foreground", children: ["messages", detail.messages.partial ? " (at least)" : ""] })] }), _jsxs("div", { className: "rounded-xl bg-muted/40 p-2.5 text-center", role: "group", "aria-label": changeCount === null
                                                        ? detail.workspace.available === false
                                                            ? "File changes unknown: the Gateway could not compare this run's workspace snapshots, so the count is not zero."
                                                            : "File changes not reported by the Gateway."
                                                        : `${changeCount} file changes recorded by the Gateway for this run.`, title: changeCount === null
                                                        ? detail.workspace.available === false
                                                            ? "The Gateway could not compare this run's workspace snapshots. That is not a measurement of zero changes."
                                                            : "The Gateway reported no file-change count for this run."
                                                        : `${changeCount} files changed, from the Gateway's before/after comparison of this run's workspace`, children: [_jsx(FileDiff, { className: "size-4 mx-auto text-primary", "aria-hidden": "true" }), changeCount === null ? (_jsxs(_Fragment, { children: [_jsx("div", { className: "text-sm font-bold mt-1 text-amber-600 dark:text-amber-400", children: "unknown" }), _jsx("div", { className: "text-[10px] text-muted-foreground", children: detail.workspace.available === false
                                                                        ? "comparison not available for this run"
                                                                        : "file changes not reported" })] })) : (_jsxs(_Fragment, { children: [_jsx("div", { className: "text-sm font-bold mt-1", children: changeCount }), _jsx("div", { className: "text-[10px] text-muted-foreground", children: "file changes" })] }))] })] })] })), _jsx(RunInspectorSection, { threadId: props.threadId, runId: selected.run_id, showPicker: false }), _jsx(RunUsagePanel, { threadId: props.threadId, runId: selected.run_id, run: selected }), _jsx(RunReplayControls, { threadId: props.threadId, runId: selected.run_id })] })), cancelNotice ? (_jsxs("p", { className: `text-[11px] flex items-start gap-1.5 ${cancelNotice.ok ? "text-emerald-700 dark:text-emerald-400" : "text-destructive"}`, children: [cancelNotice.ok ? (_jsx(Check, { className: "size-3 mt-0.5 shrink-0", "aria-hidden": "true" })) : (_jsx(AlertTriangle, { className: "size-3 mt-0.5 shrink-0", "aria-hidden": "true" })), cancelNotice.message] })) : null] })] })) }));
}
