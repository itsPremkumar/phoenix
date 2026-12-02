"use client";
import { jsx as _jsx, jsxs as _jsxs } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/jsx-runtime.js";
import React, { useRef } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/node_modules/.pnpm/react@19.3.0/node_modules/react/index.js";
import { useFocusTrap, useScrollLock } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/src/lib/__render_stub_a11y.mjs";
/** Consistent page section wrapper: title + plain-language subtitle + actions. */
export function Section(props) {
    return (_jsx("div", { className: "workspace-section flex-1 min-h-0 overflow-y-auto px-4 sm:px-6 py-5 w-full", children: _jsxs("div", { className: "max-w-6xl mx-auto space-y-4", children: [_jsxs("div", { className: "flex items-start justify-between gap-3 flex-wrap", children: [_jsxs("div", { children: [_jsx("h2", { className: "text-base font-semibold tracking-tight", children: props.title }), props.hint && (_jsx("p", { className: "text-xs text-muted-foreground mt-0.5 max-w-2xl", children: props.hint }))] }), props.actions && (_jsx("div", { className: "flex items-center gap-2 flex-wrap", children: props.actions }))] }), props.children] }) }));
}
export function StatCard(props) {
    return (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card px-3 py-2.5", children: [_jsx("div", { className: "text-sm font-bold leading-tight break-words", children: props.value }), _jsx("div", { className: "text-[10px] text-muted-foreground mt-1", children: props.label }), props.sub && (_jsx("div", { className: "text-[10px] text-muted-foreground", children: props.sub }))] }));
}
export function EmptyState(props) {
    return (_jsxs("div", { className: "rounded-2xl border border-dashed border-border/70 bg-card/50 px-6 py-10 text-center", children: [_jsx("p", { className: "text-sm font-medium", children: props.title }), props.hint && (_jsx("p", { className: "text-xs text-muted-foreground mt-1 max-w-md mx-auto", children: props.hint })), props.action && (_jsx("div", { className: "mt-3 flex justify-center", children: props.action }))] }));
}
export function ErrorBox(props) {
    return (_jsxs("div", { className: "rounded-xl border border-destructive/40 bg-destructive/5 px-3 py-2.5 text-xs flex items-center gap-2 flex-wrap", children: [_jsx("span", { className: "flex-1 min-w-40", children: props.message }), props.onRetry && (_jsx("button", { type: "button", onClick: props.onRetry, className: "px-2.5 py-1 rounded-lg border border-border text-[11px] font-medium hover:bg-muted", children: "Try again" }))] }));
}
export function Notice(props) {
    const tone = props.tone ?? "success";
    const style = tone === "success"
        ? "border-emerald-500/30 bg-emerald-500/5 text-emerald-700 dark:text-emerald-300"
        : tone === "warn"
            ? "border-amber-500/40 bg-amber-500/5 text-amber-700 dark:text-amber-300"
            : "border-border/70 bg-muted/40 text-muted-foreground";
    return (_jsx("div", { className: `rounded-xl border px-3 py-2.5 text-xs ${style}`, "data-notice-tone": tone, children: props.message }));
}
/** Labeled form field with hint text — keeps every form self-explanatory. */
export function Field(props) {
    return (_jsxs("label", { className: `block space-y-1 ${props.className || ""}`, children: [_jsx("span", { className: "text-[11px] font-semibold", children: props.label }), props.children, props.hint && (_jsx("span", { className: "block text-[11px] text-muted-foreground font-normal", children: props.hint }))] }));
}
export const inputCls = "w-full bg-card border border-border/70 rounded-xl px-3 py-2 text-xs focus:outline-none focus:ring-1 focus:ring-primary/40 text-foreground placeholder:text-muted-foreground";
export function Btn(props) {
    const base = "inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold transition-opacity disabled:opacity-40";
    const style = props.variant === "danger"
        ? "bg-destructive text-destructive-foreground hover:opacity-90"
        : props.variant === "ghost"
            ? "border border-border hover:bg-muted"
            : "bg-primary text-primary-foreground hover:opacity-95";
    return (_jsx("button", { type: props.type || "button", disabled: props.disabled, onClick: props.onClick, title: props.title, "aria-label": props.ariaLabel, "aria-current": props.ariaCurrent, className: `${base} ${style} ${props.className || ""}`, children: props.children }));
}
export function Badge(props) {
    const tone = props.tone === "green"
        ? "bg-emerald-500/10 text-emerald-600 dark:text-emerald-400"
        : props.tone === "amber"
            ? "bg-amber-500/10 text-amber-600 dark:text-amber-400"
            : props.tone === "blue"
                ? "bg-primary/10 text-primary"
                : props.tone === "indigo"
                    ? "bg-indigo-500/10 text-indigo-600 dark:text-indigo-400"
                    : props.tone === "purple"
                        ? "bg-purple-500/10 text-purple-600 dark:text-purple-400"
                        : props.tone === "cyan"
                            ? "bg-cyan-500/10 text-cyan-600 dark:text-cyan-400"
                            : props.tone === "red"
                                ? "bg-red-500/10 text-red-600 dark:text-red-400"
                                : "bg-muted text-muted-foreground";
    return (_jsx("span", { title: props.title, className: `inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded-full ${tone}`, children: props.children }));
}
/**
 * A selectable card that behaves like a real control.
 *
 * ## Why this exists
 *
 * The model catalog (`SettingsSection`) and the three theme cards were
 * `<div onClick={...} className="cursor-pointer">`. A div is not a control: it
 * is not focusable, it is absent from the tab order, and it cannot be activated
 * with Enter or Space. That made *selecting the active LLM model* — arguably
 * the most consequential control in the whole app — reachable by mouse only,
 * while every other card in the product (the `ChatShellLanding` starters, the
 * model filter pills) was a real `<button>`.
 *
 * This renders a `<button type="button">` with `role="radio"` and
 * `aria-checked`, inside a `role="radiogroup"`, so a theme or a model is
 * announced as selected and arrow keys work. It keeps the original visual
 * classes; only the element and its semantics change.
 */
export function SelectableCard(props) {
    // A caller that supplies `baseClassName` owns its own selected/unselected
    // styling (the model catalog does), so the default is not layered on top.
    const treatment = props.baseClassName
        ? ""
        : props.selected
            ? "border-primary bg-primary/5 ring-1 ring-primary"
            : "border-border/60 bg-muted/30 hover:bg-muted/60";
    return (_jsx("button", { type: "button", role: "radio", "aria-checked": props.selected, "aria-label": props.ariaLabel, title: props.title, disabled: props.disabled, onClick: props.onSelect, className: `text-left w-full rounded-xl border p-3.5 transition-all ${treatment} ${props.disabled ? "opacity-50 cursor-not-allowed" : "cursor-pointer"} ${props.className || ""}`, children: props.children }));
}
/** The accessible wrapper for a set of `SelectableCard`s. */
export function SelectableGroup(props) {
    return (_jsx("div", { role: "radiogroup", "aria-label": props.label, className: props.className, children: props.children }));
}
/**
 * Renders a Gateway capability honestly.
 *
 * `true` → "Enabled", `false` → "Disabled", `null` → "Not reported". The third
 * state is the one that used to be missing: a failed `/features` read resolved
 * to `false`, so an unreachable Gateway rendered as four confident "Disabled"
 * badges — a measurement the server had never made. Anything that is not a
 * measured `true` must not read as green.
 */
export function CapabilityBadge(props) {
    if (props.state === true)
        return _jsx(Badge, { tone: "green", children: "Enabled" });
    if (props.state === false)
        return _jsx(Badge, { tone: "gray", children: "Disabled" });
    return (_jsx(Badge, { tone: "amber", title: "The Gateway did not report this capability.", children: "Not reported" }));
}
/** Simple accessible modal drawer used by detail views. */
export function Modal(props) {
    const panelRef = useRef(null);
    useFocusTrap(panelRef, true, props.onClose);
    useScrollLock(true);
    const hasBg = props.className && /bg-/.test(props.className);
    const hasMaxW = props.className && /max-w-/.test(props.className);
    const hasBorder = props.className && /border/.test(props.className);
    const resolvedClassName = [
        "relative w-full h-full flex flex-col z-10 bg-card text-card-foreground shadow-2xl",
        !hasMaxW ? "max-w-2xl" : "",
        !hasBorder ? "border-l border-border" : "",
        props.className || "",
    ]
        .filter(Boolean)
        .join(" ");
    return (_jsxs("div", { className: "fixed inset-0 z-50 flex justify-end", role: "dialog", "aria-modal": "true", "aria-label": props.title, children: [_jsx("div", { className: "fixed inset-0 bg-black/60 backdrop-blur-[2px] transition-opacity", onClick: props.onClose }), _jsxs("div", { ref: panelRef, className: resolvedClassName, children: [_jsxs("div", { className: "p-4 px-6 border-b border-border/60 flex items-center justify-between gap-3 shrink-0 bg-card", children: [_jsxs("div", { className: "min-w-0 flex-1", children: [_jsx("h2", { className: "text-sm font-semibold truncate", children: props.title }), props.subtitle && (_jsx("p", { className: "text-[11px] text-muted-foreground mt-0.5 truncate", children: props.subtitle }))] }), _jsx("button", { type: "button", onClick: props.onClose, className: "p-1.5 rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted transition-colors text-xs font-semibold shrink-0", "aria-label": "Close", children: "\u2715" })] }), _jsx("div", { className: "flex-1 overflow-y-auto p-6 bg-card", children: props.children }), props.footer === undefined ? (_jsx("div", { className: "p-4 px-6 border-t border-border/60 shrink-0 bg-card flex justify-end", children: _jsx(Btn, { variant: "ghost", onClick: props.onClose, children: "Close" }) })) : props.footer ? (_jsx("div", { className: "p-4 px-6 border-t border-border/60 shrink-0 bg-card", children: props.footer })) : null] })] }));
}
/** Loading placeholder grid. */
export function SkeletonList(props) {
    const rows = props.rows ?? 4;
    return (_jsx("div", { className: "space-y-2", children: Array.from({ length: rows }).map((_, i) => (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card p-3 space-y-2 animate-pulse", children: [_jsx("div", { className: "h-3 rounded bg-muted w-1/3" }), _jsx("div", { className: "h-2.5 rounded bg-muted w-2/3" })] }, i))) }));
}
/* ------------------------------------------------------------------------- *
 * Workstream 0 — the design contract.
 *
 * Every one of the 36 workspace views used to invent its own header, its own
 * empty state and its own way of showing a number, so the operator relearned
 * the interface on every tab and "where am I / what can I do here" had no
 * stable answer. These five primitives are the single answer to all three.
 *
 * The rule each one carries is honesty, not styling: a measurement the Gateway
 * never made must not acquire a shape that looks like a measured one. A
 * skeleton is loading, never an empty list; "not reported" is never `0`; and a
 * read that failed says which read failed, which is the only thing that
 * distinguishes it from "there is nothing here".
 * ------------------------------------------------------------------------- */
/** Block-level loading rows that read as *loading*, not as an empty list. */
export function LoadingRows(props) {
    const rows = props.rows ?? 3;
    return (_jsxs("div", { role: "status", "aria-live": "polite", "aria-busy": "true", className: "space-y-2", "data-loading-what": props.what, children: [_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["Reading ", props.what, "\u2026"] }), _jsx("div", { className: "space-y-2", children: Array.from({ length: rows }).map((_, i) => (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card p-3 space-y-2 animate-pulse", children: [_jsx("div", { className: "h-3 rounded bg-muted w-1/3" }), _jsx("div", { className: "h-2.5 rounded bg-muted w-2/3" })] }, i))) })] }));
}
/**
 * A read that failed, named.
 *
 * `ErrorBox` says "something went wrong". This says *which* read failed and
 * carries the Gateway's own reason, because on a surface that aggregates
 * several independent routes the difference between "the conversations could
 * not be listed" and "the projects could not be listed" is the difference
 * between two different next actions.
 */
export function UnavailableNotice(props) {
    return (_jsxs("div", { className: "rounded-xl border border-amber-500/40 bg-amber-500/5 px-3 py-2.5 text-xs space-y-1.5", "data-unavailable-what": props.what, children: [_jsxs("p", { className: "font-medium text-amber-700 dark:text-amber-300", children: ["Could not read ", props.what, "."] }), _jsx("p", { className: "text-muted-foreground", children: props.reason && props.reason.trim()
                    ? props.reason
                    : "The Gateway gave no reason, so nothing here is measured — not even emptiness." }), props.onRetry && (_jsx(Btn, { variant: "ghost", onClick: props.onRetry, disabled: props.retrying, className: "!px-2.5 !py-1 text-[11px]", children: props.retrying ? "Retrying…" : "Try again" }))] }));
}
/**
 * A count, shown as what it is known to be.
 *
 * `number` — measured, render it. `null` — never render `0`: zero is a
 * measurement that says "there were none", while `null` says nobody counted,
 * and presenting the second as the first is the most common lie a metrics
 * screen tells. `"unmeasured"` is for a surface that wanted a number and
 * could not ask.
 */
export function MeasuredNumber(props) {
    if (props.value === null) {
        return (_jsx(Badge, { tone: "amber", title: "The Gateway did not report this count.", children: props.nullLabel ?? "not reported" }));
    }
    return (_jsxs(Badge, { tone: props.tone ?? "gray", children: [props.value.toLocaleString(), " ", props.value === 1 ? singular(props.noun) : props.noun] }));
}
/** Crude singulariser, enough for the count labels this file renders. */
function singular(noun) {
    if (noun.endsWith("ies"))
        return `${noun.slice(0, -3)}y`;
    if (noun.endsWith("s"))
        return noun.slice(0, -1);
    return noun;
}
/**
 * The sentence that sits under a null: what is missing, and why that is not
 * the same as zero. Paired with `MeasuredNumber` so the two never disagree.
 */
export function NullDisclosure(props) {
    return (_jsxs("p", { className: "text-[11px] text-muted-foreground", children: ["No ", props.what, " reported", props.why ? ` — ${props.why}` : "", "."] }));
}
/**
 * The one page shell.
 *
 * Governs all three axes the operator asked for. `purpose` is the sentence that
 * makes a view self-explanatory; `facts` is the row of measured counts that
 * says what is in it before anything is opened; `actions` is the only place a
 * view's controls live, so they are always in the same place.
 */
export function ViewPage(props) {
    return (_jsx("div", { className: "workspace-section flex-1 min-h-0 overflow-y-auto w-full", children: _jsxs("div", { className: "px-4 sm:px-6 py-4 max-w-6xl mx-auto space-y-4", children: [_jsxs("header", { className: "space-y-2", children: [_jsxs("div", { className: "flex items-start justify-between gap-3 flex-wrap", children: [_jsxs("div", { className: "min-w-0", children: [_jsx("h1", { className: "text-base font-semibold tracking-tight", children: props.title }), _jsx("p", { className: "text-xs text-muted-foreground mt-0.5 max-w-2xl", children: props.purpose })] }), props.actions && (_jsx("div", { className: "flex items-center gap-2 flex-wrap shrink-0", children: props.actions }))] }), props.facts && _jsx("div", { className: "flex items-center gap-1.5 flex-wrap", children: props.facts }), props.notice] }), props.children] }) }));
}
/**
 * A titled block inside a `ViewPage`, for the second level of hierarchy.
 *
 * `Section` stays the section wrapper it always was; this is the lighter
 * grouping used when a view has several independent reads that must each be
 * able to fail on their own.
 */
export function Block(props) {
    return (_jsxs("section", { className: "rounded-2xl border border-border/60 bg-card/40 overflow-hidden", children: [_jsxs("div", { className: "flex items-start justify-between gap-3 flex-wrap px-4 py-2.5 border-b border-border/50", children: [_jsxs("div", { className: "min-w-0", children: [_jsx("h2", { className: "text-[13px] font-semibold tracking-tight", children: props.title }), props.hint && _jsx("p", { className: "text-[11px] text-muted-foreground mt-0.5", children: props.hint })] }), props.actions && _jsx("div", { className: "flex items-center gap-2 shrink-0", children: props.actions })] }), _jsx("div", { className: "px-4 py-3", children: props.children })] }));
}
/** A label/value row for a detail list; the unit a whole page is built from. */
export function DetailRow(props) {
    return (_jsxs("div", { className: "flex items-baseline justify-between gap-3 py-1 border-b border-border/40 last:border-0", children: [_jsx("span", { className: "text-[11px] text-muted-foreground shrink-0", children: props.label }), _jsx("span", { className: `text-[11px] font-medium text-right min-w-0 ${props.mono ? "font-mono" : ""}`, children: props.value === null || props.value === undefined ? (_jsx("span", { className: "text-muted-foreground", children: "not reported" })) : (props.value) })] }));
}
