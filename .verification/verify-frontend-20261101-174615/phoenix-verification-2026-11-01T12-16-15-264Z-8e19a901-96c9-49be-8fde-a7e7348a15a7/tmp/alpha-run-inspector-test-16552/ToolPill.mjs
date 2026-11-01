"use client";
import { jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/jsx-runtime.js";
import React, { useState } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/index.js";
import { AlertTriangle, Bot, CheckCircle2, CheckSquare, ChevronDown, ChevronRight, CircleDashed, CircleSlash, HelpCircle, OctagonAlert, Send, ShieldAlert, Sparkles, Terminal, XCircle, } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/apps/frontend/node_modules/lucide-react/dist/esm/lucide-react.js";
const VIEWS = {
    success: {
        label: "completed",
        title: "The run reported this tool call as completed.",
        className: "text-emerald-500",
        outputHeading: "Result",
    },
    error: {
        label: "error",
        title: "The run reported an error for this tool call.",
        className: "text-red-500",
        outputHeading: "Error output",
    },
    failed: {
        label: "failed",
        title: "The run reported this tool call as failed.",
        className: "text-red-500",
        outputHeading: "Error output",
    },
    partial: {
        label: "partial",
        title: "The run reported only partial results for this tool call.",
        className: "text-amber-500",
        outputHeading: "Partial result",
    },
    running: {
        label: "running",
        title: "This tool call is still in flight.",
        className: "text-sky-500",
        outputHeading: "Output so far",
    },
    unknown: {
        label: "unknown",
        title: "A result arrived for this tool call but reported an unknown outcome.",
        className: "text-muted-foreground",
        outputHeading: "Unverified output",
    },
    "not-reported": {
        label: "no result reported",
        title: "No result has been reported for this tool call.",
        className: "text-muted-foreground",
        outputHeading: null,
    },
};
const STATUS_ICONS = {
    success: CheckCircle2,
    error: OctagonAlert,
    failed: XCircle,
    partial: AlertTriangle,
    running: CircleDashed,
    unknown: HelpCircle,
    "not-reported": CircleSlash,
};
/**
 * Map a reported `ToolCall.status` onto what the pill actually shows.
 *
 * A missing status, or a status outside the known set, resolves to
 * `"not-reported"` — never to `"success"`. The pill has no independent opinion
 * about whether a call worked; it only reports what the run said.
 */
export function toolStatusView(status) {
    const state = status === "completed" ? "success"
        : typeof status === "string" && status in VIEWS ? status
            : "not-reported";
    return {
        state,
        isSuccess: state === "success",
        isFailure: state !== "success",
        ...VIEWS[state],
    };
}
export function ToolPill({ toolCall, defaultOpen = false, duration, inFlight = false }) {
    const [isOpen, setIsOpen] = useState(defaultOpen);
    const isA2A = toolCall.name === "message_agent";
    const isApproval = toolCall.name === "request_approval";
    const isGatekeeper = toolCall.name === "verify_and_complete";
    const isAudit = toolCall.name === "audit_code";
    const targetBot = isA2A ? String(toolCall.args?.target || "teammate") : null;
    const msgContent = isA2A ? String(toolCall.args?.message || "") : null;
    // `running` is reachable only from the live path: the stream sets no status
    // until a result arrives, so without `inFlight` this resolves to the
    // honest "no result reported" that historical messages must keep.
    const status = toolStatusView(toolCall.status === undefined && inFlight ? "running" : toolCall.status);
    const StatusIcon = STATUS_ICONS[status.state];
    return (_jsxs("div", { className: `my-1.5 rounded-lg border text-xs overflow-hidden transition-colors ${isA2A ? "border-blue-500/40 bg-blue-500/5 dark:bg-blue-500/10" : "border-border/80 bg-muted/40"}`, "data-tool-id": toolCall.id, "data-tool-status": status.state, children: [_jsxs("button", { type: "button", onClick: () => setIsOpen(!isOpen), title: status.title, "aria-expanded": isOpen, className: "flex w-full items-center justify-between px-3 py-1.5 font-mono text-muted-foreground hover:bg-muted/70 transition-colors", children: [_jsxs("div", { className: "flex items-center gap-2", children: [isA2A ? (_jsxs(_Fragment, { children: [_jsx(Bot, { className: "size-3.5 text-blue-500" }), _jsx("span", { className: "font-semibold text-blue-500", children: "Agent-to-Agent DM" }), _jsxs("span", { className: "text-[11px] font-sans px-1.5 py-0.2 rounded bg-blue-500/20 text-blue-400 font-bold", children: ["\u2794 @", targetBot] })] })) : isApproval ? (_jsxs(_Fragment, { children: [_jsx(ShieldAlert, { className: "size-3.5 text-amber-500" }), _jsx("span", { className: "font-semibold text-amber-500", children: "Human Approval Gated" })] })) : isGatekeeper ? (_jsxs(_Fragment, { children: [_jsx(CheckSquare, { className: "size-3.5 text-primary" }), _jsx("span", { className: "font-semibold text-foreground/90", children: "DoD Contract Verification" })] })) : isAudit ? (_jsxs(_Fragment, { children: [_jsx(Sparkles, { className: "size-3.5 text-purple-500" }), _jsx("span", { className: "font-semibold text-purple-500", children: "Pre-Merge Audit Council" })] })) : (_jsxs(_Fragment, { children: [_jsx(Terminal, { className: "size-3.5 text-primary" }), _jsx("span", { className: "font-semibold text-foreground/90", children: toolCall.name })] })), _jsx("span", { className: `text-[10px] font-sans ${status.className}`, children: status.label }), duration && (_jsx("span", { className: "font-mono text-[10px] tabular-nums text-muted-foreground", title: "Observed by this client", children: duration }))] }), _jsxs("div", { className: "flex items-center gap-1.5", children: [_jsx(StatusIcon, { className: `size-3 ${status.className}`, "aria-label": status.label, role: "img" }), isOpen ? _jsx(ChevronDown, { className: "size-3.5" }) : _jsx(ChevronRight, { className: "size-3.5" })] })] }), isA2A && msgContent && !isOpen && (_jsxs("div", { className: "px-3 py-1 border-t border-blue-500/20 bg-blue-500/5 text-[11px] text-foreground/80 flex items-center gap-2", children: [_jsx(Send, { className: "size-3 text-blue-400 shrink-0" }), _jsxs("span", { className: "truncate italic", children: ["\"", msgContent, "\""] })] })), isOpen && (_jsxs("div", { className: "border-t border-border/60 bg-background/50 p-2.5 space-y-2", children: [_jsxs("div", { children: [_jsx("div", { className: "text-[10px] font-semibold text-muted-foreground uppercase tracking-wider mb-1", children: "Status" }), _jsxs("div", { className: `flex items-center gap-1.5 text-[11px] ${status.className}`, children: [_jsx(StatusIcon, { className: "size-3 shrink-0", "aria-hidden": "true" }), _jsx("span", { className: "font-semibold", children: status.label }), _jsxs("span", { className: "text-muted-foreground", children: ["\u2014 ", status.title] })] })] }), isA2A && msgContent ? (_jsxs("div", { children: [_jsxs("div", { className: "text-[10px] font-semibold text-blue-400 uppercase tracking-wider mb-1", children: ["Dispatched Message Body to @", targetBot] }), _jsx("div", { className: "p-2 rounded-lg bg-blue-500/10 border border-blue-500/20 text-xs font-sans whitespace-pre-wrap text-foreground", children: msgContent })] })) : (_jsxs("div", { children: [_jsx("div", { className: "text-[10px] font-semibold text-muted-foreground uppercase tracking-wider mb-1", children: "Arguments" }), _jsx("pre", { className: "p-2 rounded bg-muted/80 text-[11px] overflow-x-auto text-foreground font-mono", children: JSON.stringify(toolCall.args, null, 2) })] })), status.outputHeading && toolCall.output ? (_jsxs("div", { children: [_jsx("div", { className: `text-[10px] font-semibold uppercase tracking-wider mb-1 ${status.className}`, children: status.outputHeading }), _jsx("pre", { className: `p-2 rounded bg-muted/80 text-[11px] overflow-x-auto font-mono max-h-48 whitespace-pre-wrap ${status.isSuccess ? "text-foreground" : status.className}`, children: toolCall.output })] })) : status.state === "not-reported" ? (_jsx("div", { className: "text-[11px] text-muted-foreground italic", children: "This call reported no result, so its outcome is unknown \u2014 it is not shown as successful." })) : null] }))] }));
}
