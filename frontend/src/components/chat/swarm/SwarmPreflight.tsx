"use client";

/**
 * SwarmPreflight - one honest line about the swarm send before it is spent.
 *
 * Choosing a swarm topology changes what the send button does, but until this
 * line existed the composer showed no difference between "one answer" and "a
 * coordinator plus a pool of workers". The preflight closes that gap with the
 * four facts an operator needs before spending a prompt:
 *
 * - WHAT will run: the draft itself, verbatim, as the swarm goal;
 * - the topology, labelled from the one mode catalog (`lib/chat-modes.ts`),
 *   never a private copy of the topology list;
 * - the requested worker ceiling, with `0` spelled out as automatic sizing
 *   rather than rendered as "0 workers";
 * - that this is a multi-agent send and therefore costs more than one answer.
 *
 * It is display only. The dispatch itself stays `buildSwarmSendRequest` in
 * `lib/swarm-send.ts`, so this line can never disagree with what is posted for
 * the same mode and ceiling.
 */

import React from "react";
import { Network } from "lucide-react";
import { chatModesByGroup } from "@/lib/chat-modes";

export interface SwarmPreflightProps {
  /** The draft that will be spent as the swarm goal. */
  prompt: string;
  /** Selected topology wire value (`auto`, `parallel`, ...). */
  mode: string;
  /** Requested worker ceiling; `0` selects automatic sizing. */
  concurrency: number;
}

/** How much of the draft the line shows before it truncates. */
const PROMPT_PREVIEW_LENGTH = 140;

/** The catalog's label for a topology, or the raw value when undeclared. */
function topologyLabel(mode: string): string {
  return (
    chatModesByGroup("swarm").find((candidate) => candidate.value === mode)
      ?.label ?? mode
  );
}

/** The worker ceiling in words; `0` is automatic, never zero workers. */
function concurrencyLabel(concurrency: number): string {
  if (concurrency === 0) return "auto-sized worker pool";
  return `up to ${concurrency} worker${concurrency === 1 ? "" : "s"}`;
}

/** The goal as one bounded line, without claiming content the draft lacks. */
function promptPreview(prompt: string): string {
  const goal = prompt.trim();
  if (!goal) return "your next message";
  return goal.length > PROMPT_PREVIEW_LENGTH
    ? `${goal.slice(0, PROMPT_PREVIEW_LENGTH - 1)}…`
    : goal;
}

export function SwarmPreflight({
  prompt,
  mode,
  concurrency,
}: SwarmPreflightProps) {
  const goal = prompt.trim();
  return (
    <div
      className="mb-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-1.5 text-[11px] text-agent-ink-secondary"
      role="note"
      aria-label="Swarm send preflight"
      data-swarm-preflight
    >
      <Network
        className="size-3.5 shrink-0 text-agent-accent-1"
        aria-hidden="true"
      />
      <span className="font-medium text-agent-ink-primary">Swarm send</span>
      <span aria-hidden="true">·</span>
      <span>{topologyLabel(mode)} topology</span>
      <span aria-hidden="true">·</span>
      <span>{concurrencyLabel(concurrency)}</span>
      <span aria-hidden="true">·</span>
      <span className="text-agent-status-attention">
        multi-agent send, costlier than one answer
      </span>
      <span
        className="w-full truncate text-agent-ink-tertiary"
        title={goal || undefined}
      >
        Will run: {promptPreview(prompt)}
      </span>
    </div>
  );
}

export default SwarmPreflight;
