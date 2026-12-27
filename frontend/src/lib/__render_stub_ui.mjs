"use client";
import { jsx as _jsx, jsxs as _jsxs } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/node_modules/react/jsx-runtime.js";
import React, { useRef } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/node_modules/react/index.js";
import { useFocusTrap, useScrollLock } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/src/lib/__render_stub_a11y.mjs";
import { TAB_DISABLED, TAB_FOCUS, TabCount } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/src/lib/__render_stub_tabs.mjs";
/* ------------------------------------------------------------------------- *
 * The two placeholder words, and the rule that separates them.
 *
 * They were used interchangeably across sections, which sends the operator to
 * the wrong next step, because they answer different questions:
 *
 * - `not reported` answers "what did the server say?". It belongs to a
 *   MEASUREMENT that did not arrive: the read failed, the field was absent
 *   from the payload, or the value was never probed. Nothing is known, so it
 *   must never be rendered as `0`, `off`, `none`, or an empty box - and a
 *   retry may change it.
 * - `not set` answers "what has been configured?". It belongs to
 *   CONFIGURATION that is genuinely absent: no key, no wake word, no budget
 *   chosen. The value is known to be missing because nobody set it; a retry
 *   cannot change it, only configuring it can.
 *
 * `reportedText()` and `configuredText()` are the two helpers, so each value
 * makes that choice once, where the answer is known, instead of every view
 * spelling it differently.
 * ------------------------------------------------------------------------- */
/** The marker for a measurement the server did not send. */
export const NOT_REPORTED = "not reported";
/** The marker for configuration that was never set. */
export const NOT_SET = "not set";
/** A server-supplied value, or the marker for a read that did not answer. */
export function reportedText(value) {
    const text = value?.trim();
    return text ? text : NOT_REPORTED;
}
/** A configured value, or the marker for configuration that was never set. */
export function configuredText(value) {
    const text = value?.trim();
    return text ? text : NOT_SET;
}
/** Consistent page section wrapper: title + plain-language subtitle + actions. */
export function Section(props) {
    const headingClass = "text-base font-semibold tracking-tight";
    return (_jsx("div", { className: "workspace-section flex-1 min-h-0 overflow-y-auto px-4 sm:px-6 py-5 w-full", children: _jsxs("div", { className: "max-w-6xl mx-auto space-y-4", children: [_jsxs("div", { className: "flex items-start justify-between gap-3 flex-wrap", children: [_jsxs("div", { children: [props.headingLevel === 1 ? (_jsx("h1", { className: headingClass, children: props.title })) : (_jsx("h2", { className: headingClass, children: props.title })), props.hint && (_jsx("p", { className: "text-xs text-muted-foreground mt-0.5 max-w-2xl", children: props.hint }))] }), props.actions && (_jsx("div", { className: "flex items-center gap-2 flex-wrap", children: props.actions }))] }), props.children] }) }));
}
/**
 * The back/breadcrumb row for a page that was reached from another page.
 *
 * The pattern is the one the bot profile header already uses
 * (`components/bots/hub/AgentHubHeader.tsx`), which is why it is the one to
 * copy rather than invent:
 *
 *   <nav aria-label="Breadcrumb">
 *     <parent control: visible name, leading arrow>
 *     <span aria-current="page">current page</span>
 *   </nav>
 *
 * What it gets right that a bare icon-only back arrow does not:
 * - the parent is named in visible text, so the destination is readable
 *   without a tooltip and the accessible name is the visible name;
 * - the current page is a plain span with `aria-current="page"` - it is a
 *   location, not a second control that would navigate to itself;
 * - the row truncates instead of wrapping.
 *
 * Apply it only where a page has a parent (a detail view, or a tab that leaves
 * the page). A top-level view has no parent and renders none.
 */
export function PageCrumb(props) {
    return (_jsxs("nav", { "aria-label": "Breadcrumb", className: "flex min-w-0 items-center gap-2 text-xs", children: [_jsxs("button", { type: "button", onClick: props.onOpenParent, className: "inline-flex shrink-0 items-center gap-1 rounded-md border border-border/60 px-2 py-0.5 font-medium text-muted-foreground hover:bg-muted/40 hover:text-foreground", children: [_jsx("span", { "aria-hidden": "true", children: "\u2190" }), " ", props.parent] }), _jsx("span", { className: "truncate text-muted-foreground", "aria-current": "page", children: props.current })] }));
}
export function StatCard(props) {
    return (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card px-3 py-2.5", children: [_jsx("div", { className: "text-sm font-bold leading-tight break-words", children: props.value }), _jsx("div", { className: "text-xs text-muted-foreground mt-1", children: props.label }), props.sub && (_jsx("div", { className: "text-xs text-muted-foreground", children: props.sub }))] }));
}
/**
 * The one empty state: a title, one line saying why it is empty, and the
 * action that can fill it when there is one.
 *
 * `title` names what is empty; `hint` is the one-line reason (a measured zero
 * and a failed read are different reasons and must say so); `action` is
 * rendered only when the view can actually do something about it. A section
 * that renders its own paragraph, a bare "Nothing here", or an empty grid
 * instead of this pattern is the inconsistency this component exists to end.
 */
export function EmptyState(props) {
    return (_jsxs("div", { className: "rounded-2xl border border-dashed border-border/70 bg-card/50 px-6 py-10 text-center", children: [_jsx("p", { className: "text-sm font-medium", children: props.title }), props.hint && (_jsx("p", { className: "text-xs text-muted-foreground mt-1 max-w-md mx-auto", children: props.hint })), props.action && (_jsx("div", { className: "mt-3 flex justify-center", children: props.action }))] }));
}
export function ErrorBox(props) {
    return (_jsxs("div", { role: "alert", className: "rounded-xl border border-destructive/40 bg-destructive/5 px-3 py-2.5 text-xs flex items-center gap-2 flex-wrap", children: [_jsx("span", { className: "flex-1 min-w-40", children: props.message }), props.onRetry && (_jsx("button", { type: "button", onClick: props.onRetry, className: "px-2.5 py-1 rounded-lg border border-border text-xs font-medium hover:bg-muted", children: "Try again" })), props.onDismiss && (_jsx("button", { type: "button", onClick: props.onDismiss, className: "px-2.5 py-1 rounded-lg border border-border text-xs font-medium hover:bg-muted", children: "Dismiss" }))] }));
}
export function Notice(props) {
    const tone = props.tone ?? "neutral";
    const style = tone === "success"
        ? "border-agent-status-online/30 bg-agent-status-online/5 text-agent-status-online"
        : tone === "warn"
            ? "border-agent-status-attention/40 bg-agent-status-attention/5 text-agent-status-attention"
            : "border-border/70 bg-muted/40 text-muted-foreground";
    return (_jsx("div", { className: `rounded-xl border px-3 py-2.5 text-xs ${style}`, "data-notice-tone": tone, children: props.message }));
}
/** Host elements a `<label for>` can actually name. */
const LABELABLE_TAGS = new Set(["input", "select", "textarea", "button"]);
/**
 * Labeled form field with hint text.
 *
 * The label names the control through `htmlFor` instead of wrapping it. A
 * wrapping label made everything inside part of the accessible name - the hint
 * text included - so "Project name" was announced as "Project name Required.
 * Between 1 and 128 characters", and a composite child (an input plus a Browse
 * button) was mislabelled as one control. The hint is now a sibling referenced
 * by `aria-describedby`, which is what a description is for.
 *
 * A single labelable child receives the generated id and the description. Any
 * other shape (several children, or a wrapper element) is a group: it is named
 * by the label and described by the hint, and its inner controls keep their
 * own names and tab order.
 */
export function Field(props) {
    const id = React.useId();
    const labelId = `${id}-label`;
    const hintId = `${id}-hint`;
    const nodes = React.Children.toArray(props.children);
    const only = nodes.length === 1 ? nodes[0] : null;
    const element = React.isValidElement(only) ? only : null;
    // A fragment is not a control, and a host wrapper (`<div>` around a row of
    // controls) is a composite even when it is the only child.
    const control = element &&
        element.type !== React.Fragment &&
        (typeof element.type !== "string" || LABELABLE_TAGS.has(element.type))
        ? element
        : null;
    const controlId = control?.props.id ?? `${id}-control`;
    const existingDescription = control?.props["aria-describedby"];
    const describedBy = props.hint
        ? existingDescription
            ? `${existingDescription} ${hintId}`
            : hintId
        : undefined;
    const controlProps = { id: controlId };
    if (describedBy !== undefined)
        controlProps["aria-describedby"] = describedBy;
    return (_jsxs("div", { className: `block space-y-1 ${props.className || ""}`, children: [_jsx("label", { id: labelId, htmlFor: control ? controlId : undefined, className: "block text-xs font-semibold", children: props.label }), control ? (React.cloneElement(control, controlProps)) : nodes.length > 0 ? (_jsx("fieldset", { "aria-labelledby": labelId, className: "m-0 min-w-0 border-0 p-0 space-y-1", ...(props.hint ? { "aria-describedby": hintId } : {}), children: props.children })) : null, props.hint && (_jsx("span", { id: hintId, className: "block text-xs text-muted-foreground font-normal", children: props.hint }))] }));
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
        ? "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400"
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
    return (_jsx("span", { title: props.title, className: `inline-flex items-center gap-1 text-xs font-medium px-2 py-0.5 rounded-full ${tone}`, children: props.children }));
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
 * classes; only the element and its semantics change. A native
 * `<input type="radio">` cannot host the card's rich children, so the ARIA
 * radio stays the composite control.
 */
export function SelectableCard(props) {
    // A caller that supplies `baseClassName` owns its own selected/unselected
    // styling (the model catalog does), so the default is not layered on top.
    const treatment = props.baseClassName
        ? ""
        : props.selected
            ? "border-primary bg-primary/5 ring-1 ring-primary"
            : "border-border/60 bg-muted/30 hover:bg-muted/60";
    return (_jsx("button", { type: "button", role: "radio", "aria-checked": props.selected, "aria-label": props.ariaLabel, title: props.title, disabled: props.disabled, tabIndex: props.tabIndex, onClick: props.onSelect, className: `text-left w-full rounded-xl border p-3.5 transition-all ${treatment} ${props.disabled ? "opacity-50 cursor-not-allowed" : "cursor-pointer"} ${props.className || ""}`, children: props.children }));
}
/**
 * The radio a key moves to inside a `SelectableGroup`.
 *
 * The WAI-ARIA radio-group pattern: one tab stop, arrows move between radios
 * (wrapping), Home/End jump to the ends. `current` is `-1` when focus is not on
 * a radio yet, which the forward keys resolve to the first one.
 */
export function nextRadioIndex(key, current, count) {
    if (count <= 0)
        return null;
    switch (key) {
        case "ArrowRight":
        case "ArrowDown":
            return current < 0 ? 0 : (current + 1) % count;
        case "ArrowLeft":
        case "ArrowUp":
            return current <= 0 ? count - 1 : current - 1;
        case "Home":
            return 0;
        case "End":
            return count - 1;
        default:
            return null;
    }
}
/** The keys a radio group answers; anything else is left to the page. */
const RADIO_KEYS = [
    "ArrowRight",
    "ArrowDown",
    "ArrowLeft",
    "ArrowUp",
    "Home",
    "End",
];
/**
 * The accessible wrapper for a set of `SelectableCard`s.
 *
 * It owns the group's keyboard behaviour, not just its role: the radios used to
 * be announced as a radiogroup while every card stayed in the tab order and
 * none of the arrow keys did anything. Now exactly one card is tabbable (the
 * checked one, or the first when none is) and the arrow keys move focus and
 * selection together, as a native radio group does.
 */
export function SelectableGroup(props) {
    const items = React.Children.toArray(props.children);
    const isCard = (child) => React.isValidElement(child);
    const selectedIndex = items.findIndex((child) => isCard(child) && child.props.selected === true);
    const tabStop = selectedIndex === -1 ? 0 : selectedIndex;
    const onKeyDown = (event) => {
        if (!RADIO_KEYS.includes(event.key))
            return;
        const radios = Array.from(event.currentTarget.querySelectorAll('[role="radio"]:not([disabled])'));
        if (radios.length === 0)
            return;
        event.preventDefault();
        // Identity search over a widened view: no DOM global is required, and
        // event.target is not statically an HTMLElement.
        const current = radios.indexOf(event.target);
        const next = nextRadioIndex(event.key, current, radios.length);
        const node = next === null ? undefined : radios[next];
        if (!node)
            return;
        // Focus first, then activate through the card's own handler: the same
        // path a click takes, so the group cannot select something the card would
        // refuse (a disabled or non-selectable entry).
        node.focus();
        node.click();
    };
    // The group is programmatically focusable (-1) but not a tab stop: the
    // WAI-ARIA radio-group pattern keeps the single Tab stop on the checked
    // radio (roving tabindex below).
    return (_jsx("div", { role: "radiogroup", tabIndex: -1, "aria-label": props.label, className: props.className, onKeyDown: onKeyDown, children: items.map((child, index) => isCard(child)
            ? React.cloneElement(child, { tabIndex: index === tabStop ? 0 : -1 })
            : child) }));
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
/**
 * Simple accessible modal drawer used by detail views.
 *
 * The overlay is a native `<dialog open>` so the element itself carries the
 * dialog role instead of a hand-rolled `role="dialog"`. It is deliberately not
 * opened with `showModal()`: the drawer is a conditionally rendered slide-over
 * whose focus trap, scroll lock and non-modal backdrop are owned by
 * `useFocusTrap`/`useScrollLock` here, and `showModal()` would move it into the
 * top layer and fight that ownership. The UA's dialog chrome (margin, border,
 * padding, fit-content sizing, background, colour) is reset explicitly so the
 * fixed full-viewport frame is unchanged.
 */
export function Modal(props) {
    const panelRef = useRef(null);
    useFocusTrap(panelRef, true, props.onClose);
    useScrollLock(true);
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
    return (_jsxs("dialog", { open: true, className: "fixed inset-0 z-50 flex justify-end m-0 border-0 p-0 max-w-none max-h-none w-full h-full bg-transparent text-inherit", "aria-modal": "true", "aria-label": props.title, children: [_jsx("button", { type: "button", tabIndex: -1, "aria-label": "Close dialog", className: "fixed inset-0 bg-black/60 backdrop-blur-[2px] transition-opacity", onClick: props.onClose }), _jsxs("div", { ref: panelRef, className: resolvedClassName, children: [_jsxs("div", { className: "p-4 px-6 border-b border-border/60 flex items-center justify-between gap-3 shrink-0 bg-card", children: [_jsxs("div", { className: "min-w-0 flex-1", children: [_jsx("h2", { className: "text-sm font-semibold truncate", children: props.title }), props.subtitle && (_jsx("p", { className: "text-xs text-muted-foreground mt-0.5 truncate", children: props.subtitle }))] }), _jsx("button", { type: "button", onClick: props.onClose, className: "p-1.5 rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted transition-colors text-xs font-semibold shrink-0", "aria-label": "Close", children: "\u2715" })] }), _jsx("div", { className: "flex-1 overflow-y-auto p-6 bg-card", children: props.children }), props.footer === undefined ? (_jsx("div", { className: "p-4 px-6 border-t border-border/60 shrink-0 bg-card flex justify-end", children: _jsx(Btn, { variant: "ghost", onClick: props.onClose, children: "Close" }) })) : props.footer ? (_jsx("div", { className: "p-4 px-6 border-t border-border/60 shrink-0 bg-card", children: props.footer })) : null] })] }));
}
/**
 * Loading placeholder grid.
 *
 * Announced, not only animated: pulsing boxes are invisible to a screen
 * reader, which otherwise hears nothing while the content is on its way. The
 * status region carries a (visually hidden) line naming what is being read, so
 * "nothing here" and "not here yet" stay distinguishable. `what` defaults to
 * "content" because most callers already sit under a heading that names the
 * subject; a caller with a better noun passes it.
 */
export function SkeletonList(props) {
    const rows = props.rows ?? 4;
    const what = props.what ?? "content";
    return (_jsxs("output", { "aria-live": "polite", "aria-busy": "true", className: "block space-y-2", "data-loading-what": what, children: [_jsxs("p", { className: "sr-only", children: ["Reading ", what, "\u2026"] }), Array.from({ length: rows }, (_, row) => row).map((row) => (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card p-3 space-y-2 animate-pulse", children: [_jsx("div", { className: "h-3 rounded bg-muted w-1/3" }), _jsx("div", { className: "h-2.5 rounded bg-muted w-2/3" })] }, row)))] }));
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
    return (_jsxs("output", { "aria-live": "polite", "aria-busy": "true", className: "block space-y-2", "data-loading-what": props.what, children: [_jsxs("p", { className: "text-xs text-muted-foreground", children: ["Reading ", props.what, "\u2026"] }), _jsx("div", { className: "space-y-2", children: Array.from({ length: rows }, (_, row) => row).map((row) => (_jsxs("div", { className: "rounded-xl border border-border/60 bg-card p-3 space-y-2 animate-pulse", children: [_jsx("div", { className: "h-3 rounded bg-muted w-1/3" }), _jsx("div", { className: "h-2.5 rounded bg-muted w-2/3" })] }, row))) })] }));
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
    return (_jsxs("div", { className: "rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 px-3 py-2.5 text-xs space-y-1.5", "data-unavailable-what": props.what, children: [_jsxs("p", { className: "font-medium text-agent-status-attention", children: ["Could not read ", props.what, "."] }), _jsx("p", { className: "text-muted-foreground", children: props.reason?.trim()
                    ? props.reason
                    : "The Gateway gave no reason, so nothing here is measured — not even emptiness." }), props.onRetry && (_jsx(Btn, { variant: "ghost", onClick: props.onRetry, disabled: props.retrying, className: "!px-2.5 !py-1 text-xs", children: props.retrying ? "Retrying…" : "Try again" }))] }));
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
        return (_jsx(Badge, { tone: "amber", title: "The Gateway did not report this count.", children: props.nullLabel ?? NOT_REPORTED }));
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
    return (_jsxs("p", { className: "text-xs text-muted-foreground", children: ["No ", props.what, " reported", props.why ? ` — ${props.why}` : "", "."] }));
}
/**
 * A titled block for the second level of hierarchy under a page heading.
 *
 * `Section` stays the section wrapper it always was; this is the lighter
 * grouping used when a view has several independent reads that must each be
 * able to fail on their own.
 */
export function Block(props) {
    return (_jsxs("section", { className: "rounded-2xl border border-border/60 bg-card/40 overflow-hidden", children: [_jsxs("div", { className: "flex items-start justify-between gap-3 flex-wrap px-4 py-2.5 border-b border-border/50", children: [_jsxs("div", { className: "min-w-0", children: [_jsx("h2", { className: "text-[13px] font-semibold tracking-tight", children: props.title }), props.hint && _jsx("p", { className: "text-xs text-muted-foreground mt-0.5", children: props.hint })] }), props.actions && _jsx("div", { className: "flex items-center gap-2 shrink-0", children: props.actions })] }), _jsx("div", { className: "px-4 py-3", children: props.children })] }));
}
/** A label/value row for a detail list; the unit a whole page is built from. */
export function DetailRow(props) {
    return (_jsxs("div", { className: "flex items-baseline justify-between gap-3 py-1 border-b border-border/40 last:border-0", children: [_jsx("span", { className: "text-xs text-muted-foreground shrink-0", children: props.label }), _jsx("span", { className: `text-xs font-medium text-right min-w-0 ${props.mono ? "font-mono" : ""}`, children: props.value === null || props.value === undefined ? (_jsx("span", { className: "text-muted-foreground", children: NOT_REPORTED })) : (props.value) })] }));
}
/**
 * The id pair for one `SubTabs` tab and the panel region it drives.
 *
 * The strip controls one region whose content follows the selected tab, so
 * every tab shares the same panel id while each tab keeps its own id. A
 * consumer renders its active view as
 * `<div role="tabpanel" id={subTabIds(base, active).panel}
 * aria-labelledby={subTabIds(base, active).tab}>` and passes the same `base`
 * as the strip's `id`, so `aria-controls` always resolves to a real element.
 */
export function subTabIds(baseId, tabId) {
    return { tab: `${baseId}-tab-${tabId}`, panel: `${baseId}-panel` };
}
/**
 * The tab a key moves to in a horizontal `SubTabs` strip, or `null`.
 *
 * ArrowRight/ArrowLeft wrap, Home/End jump to the ends, and a disabled tab is
 * skipped in the direction of travel; any other key is not hijacked (it keeps
 * its normal button behaviour). `activeId` that matches no tab starts from the
 * first one, mirroring the strip's roving tab stop.
 */
export function nextSubTabId(tabs, activeId, key) {
    if (!tabs.length)
        return null;
    /** The first enabled tab from `from` moving `step` at a time, wrapping. */
    const findEnabled = (from, step) => {
        for (let offset = 0; offset < tabs.length; offset += 1) {
            const index = (((from + step * offset) % tabs.length) + tabs.length) % tabs.length;
            const tab = tabs[index];
            if (tab && !tab.disabled)
                return tab.id;
        }
        return null;
    };
    const found = tabs.findIndex((tab) => tab.id === activeId);
    const from = Math.max(found, 0);
    switch (key) {
        case "ArrowRight":
            return findEnabled(from + 1, 1);
        case "ArrowLeft":
            return findEnabled(from - 1, -1);
        case "Home":
            return findEnabled(0, 1);
        case "End":
            return findEnabled(tabs.length - 1, -1);
        default:
            return null;
    }
}
/**
 * The small tab strip for a section's sub-views.
 *
 * One owner for the copies `ForgeSection`, `ProtocolsSection` and
 * `WorkflowsSection` carried; the local variants' `min-h-6` comfortable-click
 * floor and per-tab `title` are part of this contract now.
 *
 * The strip is a real ARIA tablist: each control is a `tab` with its selected
 * state announced and an `aria-controls` link to the panel region, and the
 * tablist owns a single roving tab stop (Tab enters once, Arrow/Home/End move
 * inside, wrapping, with focus following selection). Items are the shared
 * `TabItem`, so a measured count renders the one pill and a disabled tab is
 * skipped. The consumer owns the matching `tabpanel`; see {@link subTabIds}
 * for the id convention.
 */
export function SubTabs(props) {
    const generatedId = React.useId();
    const baseId = props.id ?? generatedId;
    const ariaLabel = props.ariaLabel ?? props["aria-label"];
    const tabRefs = React.useRef([]);
    const selectedIndex = props.tabs.findIndex((t) => t.id === props.value);
    const initialIndex = selectedIndex === -1 ? 0 : selectedIndex;
    const firstEnabled = props.tabs.findIndex((t) => !t.disabled);
    const rovingIndex = props.tabs[initialIndex]?.disabled ? firstEnabled : initialIndex;
    const onKeyDown = (event) => {
        const active = props.tabs[rovingIndex];
        if (!active)
            return;
        const next = nextSubTabId(props.tabs, active.id, event.key);
        if (next === null)
            return;
        event.preventDefault();
        const nextIndex = props.tabs.findIndex((t) => t.id === next);
        tabRefs.current[nextIndex]?.focus();
        props.onChange(next);
    };
    return (_jsx("div", { role: "tablist", tabIndex: -1, "aria-label": ariaLabel, onKeyDown: onKeyDown, className: "flex gap-1 rounded-xl bg-muted/60 p-1 w-fit flex-wrap", children: props.tabs.map((t, index) => {
            const selected = t.id === props.value;
            return (_jsxs("button", { ref: (node) => {
                    tabRefs.current[index] = node;
                }, id: subTabIds(baseId, t.id).tab, type: "button", role: "tab", "aria-selected": selected, "aria-controls": subTabIds(baseId, t.id).panel, disabled: t.disabled, tabIndex: index === rovingIndex ? 0 : -1, title: t.title, onClick: () => props.onChange(t.id), className: `px-3 py-1.5 min-h-6 inline-flex items-center gap-1.5 rounded-lg text-xs font-semibold transition-colors ${TAB_FOCUS} ${TAB_DISABLED} ${selected ? "bg-card shadow" : "text-muted-foreground hover:text-foreground"}`, children: [t.label, typeof t.count === "number" ? _jsx(TabCount, { count: t.count }) : null] }, t.id));
        }) }));
}
/**
 * A titled card inside a section, with optional trailing chrome.
 *
 * One owner for the identical copies `RunInspectorSection` and
 * `RunInspectorTimeline` carried. The local `Panel`s in
 * `ProjectInspectorSection` and `WorkforceSection` have different props and
 * are not this component.
 */
export function Panel(props) {
    return (_jsxs("section", { className: "rounded-2xl border border-border/60 bg-card p-4 space-y-3", children: [_jsxs("div", { className: "flex items-center justify-between gap-2 flex-wrap", children: [_jsxs("h3", { className: "text-sm font-semibold flex items-center gap-1.5", children: [props.icon, props.title] }), props.aside] }), props.children] }));
}
