"use client";

import {
  Bot,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Send,
  ShieldAlert,
  Sparkles,
  Terminal,
} from "lucide-react";
import { useState } from "react";
import { text } from "@/lib/api-envelope";
/**
 * Every state a tool call can be shown in - defined in `lib/tool-status.ts`
 * (a lib module may not import a component) and re-exported here so existing
 * consumers keep their import path. See that module for the state semantics.
 */
import type { ToolStatusState } from "@/lib/tool-status";
import { TOOL_STATUS_ICONS as STATUS_ICONS, TOOL_STATUS_VIEWS as VIEWS } from "@/lib/ui-catalog";
import type { ToolCall, ToolCallStatus } from "@/types/chat";

export type { ToolStatusState };

export type ToolStatusView = {
  /** Resolved state; drives the icon, colour, wording and data attribute. */
  state: ToolStatusState;
  /** True only for a result the run actually reported as completed. */
  isSuccess: boolean;
  /** True for any state that must never read as success. */
  isFailure: boolean;
  label: string;
  /** Accessible description of the state. */
  title: string;
  /** Tailwind classes for both the status icon and the status label. */
  className: string;
  /** Heading for the tool-output block, or null when there is nothing to show. */
  outputHeading: string | null;
};

/**
 * Map a reported `ToolCall.status` onto what the pill actually shows.
 *
 * A missing status, or a status outside the known set, resolves to
 * `"not-reported"` — never to `"success"`. The pill has no independent opinion
 * about whether a call worked; it only reports what the run said.
 */
export function toolStatusView(status?: ToolCallStatus): ToolStatusView {
  const state: ToolStatusState =
    status === "completed"
      ? "success"
      : typeof status === "string" && status in VIEWS
        ? status
        : "not-reported";
  return {
    state,
    isSuccess: state === "success",
    isFailure: state !== "success",
    ...VIEWS[state],
  };
}

interface ToolPillProps {
  toolCall: ToolCall;
  /** Start expanded. Optional; the collapsed pill is the default. */
  defaultOpen?: boolean;
  /**
   * Client-observed duration of this call, pre-formatted (e.g. `"4s"`).
   * Empty/absent renders nothing — a duration this UI did not measure is
   * never invented, so a call restored from history simply shows none.
   */
  duration?: string;
  /**
   * True while the run that issued this call is still in flight.
   *
   * A call with no reported result means two different things depending on
   * that: still running, or finished without reporting. Only the run's own
   * state can tell them apart, so `inFlight` decides which of the two already
   * honest labels is correct. With it absent — every historical message — the
   * call renders `not-reported`, exactly as before.
   */
  inFlight?: boolean;
}

export function ToolPill({
  toolCall,
  defaultOpen = false,
  duration,
  inFlight = false,
}: ToolPillProps) {
  const [isOpen, setIsOpen] = useState(defaultOpen);
  const isA2A = toolCall.name === "message_agent";
  const isApproval = toolCall.name === "request_approval";
  const isGatekeeper = toolCall.name === "verify_and_complete";
  const isAudit = toolCall.name === "audit_code";

  // `args` is unvalidated wire JSON: an object would stringify as
  // "[object Object]", so only scalars are shown and anything else falls back.
  const targetBot = isA2A ? text(toolCall.args?.["target"], "teammate") || "teammate" : null;
  const msgContent = isA2A ? text(toolCall.args?.["message"]) : null;

  // `running` is reachable only from the live path: the stream sets no status
  // until a result arrives, so without `inFlight` this resolves to the
  // honest "no result reported" that historical messages must keep.
  const status = toolStatusView(
    toolCall.status === undefined && inFlight ? "running" : toolCall.status,
  );
  const StatusIcon = STATUS_ICONS[status.state];

  return (
    <div
      className={`my-1.5 rounded-lg border text-xs overflow-hidden transition-colors ${
        isA2A
          ? "border-blue-500/40 bg-blue-500/5 dark:bg-blue-500/10"
          : "border-border/80 bg-muted/40"
      }`}
      data-tool-id={toolCall.id}
      data-tool-status={status.state}
    >
      <button
        type="button"
        onClick={() => setIsOpen(!isOpen)}
        title={status.title}
        aria-expanded={isOpen}
        className="flex w-full items-center justify-between px-3 py-1.5 font-mono text-muted-foreground hover:bg-muted/70 transition-colors"
      >
        <div className="flex items-center gap-2">
          {isA2A ? (
            <>
              <Bot className="size-3.5 text-blue-500" />
              <span className="font-semibold text-blue-500">Agent-to-Agent DM</span>
              <span className="text-[11px] font-sans px-1.5 py-0.2 rounded bg-blue-500/20 text-blue-400 font-bold">
                ➔ @{targetBot}
              </span>
            </>
          ) : isApproval ? (
            <>
              <ShieldAlert className="size-3.5 text-amber-500" />
              <span className="font-semibold text-amber-500">Human Approval Gated</span>
            </>
          ) : isGatekeeper ? (
            <>
              {/* Accent marks the tool KIND only. Outcome is carried by the
                  status chip on the right, so this can never contradict it. */}
              <CheckSquare className="size-3.5 text-primary" />
              <span className="font-semibold text-foreground/90">DoD Contract Verification</span>
            </>
          ) : isAudit ? (
            <>
              <Sparkles className="size-3.5 text-purple-500" />
              <span className="font-semibold text-purple-500">Pre-Merge Audit Council</span>
            </>
          ) : (
            <>
              <Terminal className="size-3.5 text-primary" />
              <span className="font-semibold text-foreground/90">{toolCall.name}</span>
            </>
          )}
          <span className={`text-[11px] font-sans ${status.className}`}>{status.label}</span>
          {duration && (
            <span
              className="font-mono text-[11px] tabular-nums text-muted-foreground"
              title="Observed by this client"
            >
              {duration}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <StatusIcon className={`size-3 ${status.className}`} aria-hidden="true" />
          {isOpen ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
        </div>
      </button>

      {/* Special Quick-Preview for A2A Message without opening JSON */}
      {isA2A && msgContent && !isOpen && (
        <div className="px-3 py-1 border-t border-blue-500/20 bg-blue-500/5 text-[11px] text-foreground/80 flex items-center gap-2">
          <Send className="size-3 text-blue-400 shrink-0" />
          <span className="truncate italic">"{msgContent}"</span>
        </div>
      )}

      {isOpen && (
        <div className="border-t border-border/60 bg-background/50 p-2.5 space-y-2">
          <div>
            <div className="text-[11px] font-semibold text-muted-foreground uppercase tracking-wider mb-1">
              Status
            </div>
            <div className={`flex items-center gap-1.5 text-[11px] ${status.className}`}>
              <StatusIcon className="size-3 shrink-0" aria-hidden="true" />
              <span className="font-semibold">{status.label}</span>
              <span className="text-muted-foreground">— {status.title}</span>
            </div>
          </div>
          {isA2A && msgContent ? (
            <div>
              <div className="text-[11px] font-semibold text-blue-400 uppercase tracking-wider mb-1">
                Dispatched Message Body to @{targetBot}
              </div>
              <div className="p-2 rounded-lg bg-blue-500/10 border border-blue-500/20 text-xs font-sans whitespace-pre-wrap text-foreground">
                {msgContent}
              </div>
            </div>
          ) : (
            <div>
              <div className="text-[11px] font-semibold text-muted-foreground uppercase tracking-wider mb-1">
                Arguments
              </div>
              <pre className="p-2 rounded bg-muted/80 text-[11px] overflow-x-auto text-foreground font-mono">
                {JSON.stringify(toolCall.args, null, 2)}
              </pre>
            </div>
          )}
          {status.outputHeading && toolCall.output ? (
            <div>
              <div
                className={`text-[11px] font-semibold uppercase tracking-wider mb-1 ${status.className}`}
              >
                {status.outputHeading}
              </div>
              <pre
                className={`p-2 rounded bg-muted/80 text-[11px] overflow-x-auto font-mono max-h-48 whitespace-pre-wrap ${
                  status.isSuccess ? "text-foreground" : status.className
                }`}
              >
                {toolCall.output}
              </pre>
            </div>
          ) : status.state === "not-reported" ? (
            <div className="text-[11px] text-muted-foreground italic">
              This call reported no result, so its outcome is unknown — it is not shown as
              successful.
            </div>
          ) : null}
        </div>
      )}
    </div>
  );
}
