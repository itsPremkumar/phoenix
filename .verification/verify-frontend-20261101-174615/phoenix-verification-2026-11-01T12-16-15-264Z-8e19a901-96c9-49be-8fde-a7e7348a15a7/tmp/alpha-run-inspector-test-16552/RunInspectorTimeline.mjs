"use client";
import { jsxs as _jsxs, jsx as _jsx, Fragment as _Fragment } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/jsx-runtime.js";
import React, { useMemo, useState } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/index.js";
import { AlertTriangle, Flag, Waypoints } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/lucide-react/dist/esm/lucide-react.js";
import { Badge, ErrorBox } from "./ui.mjs";
import { absoluteStamp, clockTime } from "./time.mjs";
import { TIMELINE_FILTERS, filterCount, filterTimelineEvents, timelineFilterLabel, timelineNoMatchMessage, timelineSummary, } from "./runs-inspector-timeline.mjs";
/**
 * The colour for a severity. Only the colour is a presentation choice — the
 * word itself is always the run's own `severity`, rendered verbatim.
 */
function severityTone(severity) {
    if (severity === "error")
        return "red";
    if (severity === "warn")
        return "amber";
    return "gray";
}
/** A time the server gave us, or the honest "not reported". */
function stamp(value) {
    return absoluteStamp(value) ?? "time not reported";
}
/**
 * The short clock reading, or the same "not reported" wording.
 *
 * Deliberately not `--:--`: that glyph is what midnight looks like, and a row
 * the Gateway gave no time for must not read as though it were recorded at the
 * start of a day.
 */
function shortTime(value) {
    return clockTime(value) ?? "time not reported";
}
/**
 * The inspector's panel chrome.
 *
 * The inspector's own `Panel` is private to `RunInspectorSection.tsx`, so the
 * same markup is reproduced here rather than imported: this component has to
 * read as one more panel in that stack, not as a differently shaped card.
 */
function Panel(props) {
    return (_jsxs("section", { className: "rounded-2xl border border-border/60 bg-card p-4 space-y-3", children: [_jsxs("div", { className: "flex items-center justify-between gap-2 flex-wrap", children: [_jsxs("h3", { className: "text-sm font-semibold flex items-center gap-1.5", children: [props.icon, props.title] }), props.aside] }), props.children] }));
}
/** A bounded preview of a persisted payload. */
function Payload(props) {
    const limit = props.maxChars ?? 1800;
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
    if (body.length > limit) {
        // A bounded preview that says how much it dropped; truncating silently would
        // let a short payload read as the whole record.
        return (_jsxs("div", { className: "space-y-1", children: [_jsxs("p", { className: "text-[10px] font-semibold text-muted-foreground", children: [props.label, " \u2014 first ", limit, " of ", body.length, " characters"] }), _jsx("pre", { className: "rounded-lg bg-muted/40 px-2 py-1.5 text-[10px] font-mono whitespace-pre-wrap break-all max-h-72 overflow-y-auto", children: body.slice(0, limit) }), _jsxs("p", { className: "text-[10px] text-amber-700 dark:text-amber-400", children: [body.length - limit, " more characters are not shown; this preview is bounded, not the whole ", props.label, "."] })] }));
    }
    return (_jsxs("div", { className: "space-y-1", children: [_jsx("p", { className: "text-[10px] font-semibold text-muted-foreground", children: props.label }), _jsx("pre", { className: "rounded-lg bg-muted/40 px-2 py-1.5 text-[10px] font-mono whitespace-pre-wrap break-all max-h-72 overflow-y-auto", children: body })] }));
}
/* ── the filter controls ───────────────────────────────────────────────────── */
/**
 * The icon per filter.
 *
 * `All` and `Errors` reuse the inspector's own icons — the stream's `Waypoints`
 * and the failure `AlertTriangle` — so a filter and the thing it filters look
 * the same here as they do beside it. `Warnings` is deliberately a third glyph:
 * a warning on this stream is a *recorded intervention that is not a failure*,
 * and reusing the error triangle would erase the one distinction the run's own
 * severity makes.
 */
function FilterIcon(props) {
    if (props.id === "errors")
        return _jsx(AlertTriangle, { className: "size-3" });
    if (props.id === "warnings")
        return _jsx(Flag, { className: "size-3" });
    return _jsx(Waypoints, { className: "size-3" });
}
/**
 * One filter as a real button.
 *
 * `aria-pressed` carries the state, so the control is keyboard reachable and
 * reads as a toggle rather than as a link. The count beside the label is the
 * number of rows the button will show, and the label names only what it keeps —
 * an `Errors` button never lists a warning.
 */
function FilterButton(props) {
    const { option } = props;
    return (_jsxs("button", { type: "button", "aria-pressed": props.active, onClick: () => props.onSelect(option.id), title: `Show only the ${option.label.toLowerCase()} this run recorded (${props.count})`, className: `inline-flex items-center gap-1.5 rounded-xl border px-2.5 py-1.5 text-[11px] transition-colors ${props.active
            ? "border-primary ring-1 ring-primary/30 bg-primary/5 font-semibold"
            : "border-border/60 hover:border-primary/40 text-muted-foreground hover:text-foreground"}`, children: [_jsx(FilterIcon, { id: option.id }), option.label, _jsx("span", { className: "font-mono text-[10px] text-muted-foreground", children: props.count })] }));
}
/* ── the event rows ────────────────────────────────────────────────────────── */
function EventRow(props) {
    const { event } = props;
    return (_jsxs("li", { className: "rounded-lg bg-muted/30 px-2.5 py-1.5", children: [_jsxs("div", { className: "flex items-center gap-2 flex-wrap text-[10px]", children: [_jsx("span", { title: `severity "${event.severity}", classified by this client from the event type — not a severity the Gateway published`, children: _jsx(Badge, { tone: severityTone(event.severity), children: event.severity }) }), _jsx("span", { className: "font-mono font-semibold", children: event.eventType }), _jsx("span", { className: "font-mono text-muted-foreground", title: "the Gateway's own category for this event", children: event.category }), event.seq !== null && (_jsxs("span", { className: "font-mono text-muted-foreground", title: "the thread-global sequence the store assigned", children: ["seq ", event.seq] })), event.taskId !== null && (_jsxs("span", { className: "font-mono text-muted-foreground", title: "metadata.task_id \u2014 the delegated subagent this event belongs to", children: ["task ", event.taskId] })), _jsx("span", { className: "ml-auto font-mono text-muted-foreground", title: event.createdAt === null ? "the Gateway reported no time for this event" : stamp(event.createdAt), children: shortTime(event.createdAt) })] }), _jsxs("details", { className: "mt-1", children: [_jsx("summary", { className: "text-[10px] text-muted-foreground cursor-pointer select-none", title: "Expand the raw payload and metadata exactly as the Gateway persisted them", children: "payload & metadata" }), _jsxs("div", { className: "mt-1 space-y-1", children: [_jsx(Payload, { value: event.content, label: "content", maxChars: 1800 }), Object.keys(event.metadata).length > 0 ? (_jsx(Payload, { value: event.metadata, label: "metadata", maxChars: 1200 })) : (_jsx("p", { className: "text-[11px] italic text-muted-foreground", children: "This event carries no metadata." }))] })] })] }));
}
/* ── the summary line ──────────────────────────────────────────────────────── */
/** Counts and store-order time boundaries, in words the server supports. */
function SummaryLine(props) {
    const { summary } = props;
    return (_jsxs("p", { className: "text-[10px] text-muted-foreground font-mono", title: `first ${stamp(summary.first)} · last ${stamp(summary.last)}`, children: [summary.errors, " error", summary.errors === 1 ? "" : "s", " \u00B7 ", summary.warnings, " warning", summary.warnings === 1 ? "" : "s", " \u00B7 ", summary.info, " info \u00B7", " ", summary.first === null || summary.last === null ? ("no event in this read reported a time") : (_jsxs(_Fragment, { children: ["first ", shortTime(summary.first), " \u00B7 last ", shortTime(summary.last)] }))] }));
}
/* ── the surface ───────────────────────────────────────────────────────────── */
/** A stable empty list, so an unread timeline does not churn the memos below. */
const NO_EVENTS = [];
export function RunInspectorTimeline(props) {
    const [filter, setFilter] = useState("all");
    const events = props.timeline === null ? NO_EVENTS : props.timeline.events;
    const summary = useMemo(() => timelineSummary(events), [events]);
    const visible = useMemo(() => filterTimelineEvents(events, filter), [events, filter]);
    // A failed read is not an empty read, so nothing derived from the events is
    // shown at all — no count in the title, no summary, no filter counts.
    const failed = props.error !== null;
    return (_jsx(Panel, { title: `Event timeline${failed || !props.timeline ? "" : ` (${props.timeline.events.length})`}`, icon: _jsx(Waypoints, { className: "size-4 text-primary" }), aside: failed || !props.timeline ? null : !props.timeline.complete ? (_jsx(Badge, { tone: "amber", children: "partial read" })) : (_jsx(Badge, { tone: "gray", children: "complete" })), children: props.error ? (_jsx(ErrorBox, { message: `This run's event stream could not be read, so the timeline is unavailable. (${props.error})` })) : props.timeline === null ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Reading the run\u2019s event stream\u2026" })) : props.timeline.events.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: "The Gateway reported no persisted events for this run. That is the server\u2019s answer, not a failed read." })) : (_jsxs(_Fragment, { children: [_jsx("p", { className: "text-[11px] text-muted-foreground", children: "Every category the run journalled, in store order. The type and category are the server\u2019s own strings." }), _jsx(SummaryLine, { summary: summary }), _jsx("div", { className: "flex items-center gap-1.5 flex-wrap", role: "group", "aria-label": "Filter this run's events", children: TIMELINE_FILTERS.map((option) => (_jsx(FilterButton, { option: option, active: filter === option.id, count: filterCount(summary, option.id), onSelect: setFilter }, option.id))) }), visible.length === 0 ? (_jsx("p", { className: "text-[11px] text-muted-foreground", children: timelineNoMatchMessage(filter, summary) })) : (_jsx("ol", { className: "space-y-1.5 max-h-[28rem] overflow-y-auto pr-1", children: visible.map((event, i) => (_jsx(EventRow, { event: event }, `${event.seq ?? "?"}-${i}`))) })), visible.length < summary.total && (_jsxs("p", { className: "text-[10px] text-muted-foreground", children: ["Showing ", visible.length, " of ", summary.total, " events. The other ", summary.total - visible.length, " are hidden by the ", timelineFilterLabel(filter), " filter, not dropped."] })), !props.timeline.complete && (_jsx("p", { className: "text-[11px] text-amber-600 dark:text-amber-400", children: "Partial: the bounded read stopped before the end of this run\u2019s event stream, so later events are not shown." }))] })) }));
}
