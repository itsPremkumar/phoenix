"use client";

import type React from "react";
import { scalarValueText } from "@/lib/scalar-value";
import type { SwarmAction } from "@/lib/teamops";
import { absoluteStamp, clockTime, type TimeInput } from "@/lib/time";

/**
 * Compact clock stamp for a message row.
 *
 * Returns nothing at all when the row carries no readable stamp: these rows
 * come from three different endpoints, and a row none of them stamped must not
 * inherit the time this page happened to render.
 */
export function rowStamp(value: TimeInput) {
  const stamp = clockTime(value);
  if (!stamp) return null;
  return (
    <span
      className="ml-1.5 text-xs font-normal text-muted-foreground tabular-nums"
      title={absoluteStamp(value) ?? undefined}
    >
      {stamp}
    </span>
  );
}

/**
 * A titled card on the operations surfaces.
 *
 * Shared by the section's war room and every subtab panel so a panel never
 * imports upward from the section that mounts it.
 */
export function OpsCard(props: {
  id: string;
  title: string;
  description: string;
  icon: React.ReactNode;
  badge?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section
      aria-labelledby={props.id}
      className="rounded-xl border border-agent-line-subtle bg-agent-surface-card p-4"
    >
      <div className="flex items-start gap-2.5">
        <span
          aria-hidden="true"
          className="mt-0.5 grid size-8 shrink-0 place-items-center rounded-lg bg-agent-surface-raised text-agent-ink-secondary"
        >
          {props.icon}
        </span>
        <div className="min-w-0 flex-1">
          <h2 id={props.id} className="text-sm font-semibold text-agent-ink-primary">
            {props.title}
          </h2>
          <p className="mt-0.5 text-xs text-agent-ink-secondary">{props.description}</p>
        </div>
        {props.badge !== undefined && props.badge !== null ? (
          <div className="shrink-0">{props.badge}</div>
        ) : null}
      </div>
      <div className="mt-3">{props.children}</div>
    </section>
  );
}

/**
 * One failure flag per read, so a failed read names itself.
 *
 * The named keys are the reads the Team Ops section performs; the index
 * signature keeps the tab counter (`readErrors[key]`) working for any key.
 */
export interface ReadErrorMap {
  groups?: string | null;
  workers?: string | null;
  swarms?: string | null;
  jobs?: string | null;
  mcp?: string | null;
  digest?: string | null;
  kpis?: string | null;
  [key: string]: string | null | undefined;
}

export type ReadState<T> =
  { status: "loading" } | { status: "ready"; value: T } | { status: "error"; reason: string };

export function textOf(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value : null;
}

/** Readable one-liner for a server value that has no dedicated projection. */
export function describeServerValue(value: unknown): string {
  const scalarText = scalarValueText(value);
  if (scalarText !== null) return scalarText;
  if (Array.isArray(value)) {
    return value.length === 0
      ? "none"
      : value
          .map((item) => describeServerValue(item))
          .join(", ")
          .slice(0, 240);
  }
  if (typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>);
    if (entries.length === 0) return "none";
    return entries
      .map(([key, item]) => `${key}: ${describeServerValue(item)}`)
      .join(" · ")
      .slice(0, 240);
  }
  return typeof value === "bigint" ? value.toString() : "not reported";
}

/** A destructive action waiting for the shared ConfirmDialog. */
export interface OpsConfirm {
  title: string;
  description: string;
  confirmLabel: string;
  destructive: boolean;
  run: () => Promise<void>;
}

/** The workbench's confirmation payload; every field but the action is optional. */
export interface WorkbenchConfirm {
  title: string;
  description?: string;
  confirmLabel: string;
  destructive?: boolean;
  run: () => Promise<void>;
}

/**
 * The server's own terminal statuses.
 *
 * `SwarmPlan.status` documents `planning, running, paused, aggregating,
 * verifying, completed, failed, cancelled, budget_exhausted, stalled`
 * (alpha/swarm/models.py:405). A status OUTSIDE that list — including the empty
 * string an absent field now maps to — is shown verbatim but is not given the
 * full verb set, because the verbs here are state transitions and guessing a
 * transition for an unrecognised state is how a "Run" appears on a swarm the
 * server considers finished. Only "Cancel" is offered, which is safe from any
 * state.
 */
const SWARM_TERMINAL = ["completed", "failed", "cancelled", "budget_exhausted", "stalled"];
const SWARM_KNOWN = [
  "planning",
  "running",
  "paused",
  "aggregating",
  "verifying",
  "completed",
  "failed",
  "cancelled",
  "budget_exhausted",
  "stalled",
];

export function swarmActions(status: string): SwarmAction[] {
  if (SWARM_TERMINAL.includes(status)) return [];
  if (status === "paused") return ["resume", "cancel"];
  // A status this build has no name for: display it, offer only the safe verb.
  if (!SWARM_KNOWN.includes(status)) return ["cancel"];
  return ["run-async", "step", "pause", "cancel"];
}
