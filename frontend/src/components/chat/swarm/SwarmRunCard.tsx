"use client";

/**
 * SwarmRunCard - the docked receipt for a swarm this chat dispatched.
 *
 * After `POST /swarms` + `run-async` succeeds, ChatView pins the created id.
 * This card is what the operator sees for that pin: which swarm is running,
 * the disclosure that opens the full monitor, and a hand-off to Team Ops for
 * lifecycle controls. It renders nothing without a dispatched swarm, so an
 * idle conversation never shows a run card (and the board inside it can never
 * mount from a stale open flag).
 *
 * Read-only by construction: the only actions are "open the board" and "go to
 * Team Ops", which owns pause/resume/cancel. Two owners for one lifecycle
 * action is how their copies drift.
 */

import type React from "react";
import { ChevronDown, ChevronUp, Layers3 } from "lucide-react";

export interface SwarmRunCardProps {
  /** The swarm this chat dispatched, or null when nothing was dispatched. */
  swarmId: string | null;
  /** Whether the full board is disclosed. */
  boardOpen: boolean;
  /** Reveal or hide the full board. */
  onToggleBoard: () => void;
  /** Hand the operator to Team Ops, which owns every lifecycle control. */
  onOpenTeamOps?: () => void;
  /** The full board; mounted by the caller only while `boardOpen` is true. */
  children?: React.ReactNode;
}

export function SwarmRunCard({
  swarmId,
  boardOpen,
  onToggleBoard,
  onOpenTeamOps,
  children,
}: SwarmRunCardProps) {
  // No dispatched swarm, no card. This is also the guard that keeps a stale
  // `boardOpen` from mounting the board in an idle conversation.
  if (!swarmId) return null;

  return (
    <section
      className="mb-1 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-1.5"
      aria-label="Swarm run"
      data-swarm-run-card
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px]">
        <Layers3
          className="size-3.5 shrink-0 text-agent-accent-1"
          aria-hidden="true"
        />
        <span className="font-medium text-agent-ink-primary">
          Swarm dispatched
        </span>
        <span
          className="min-w-0 truncate font-mono text-agent-ink-tertiary"
          title={swarmId}
        >
          {swarmId}
        </span>
        <span className="ml-auto flex items-center gap-2">
          {onOpenTeamOps && (
            <button
              type="button"
              onClick={onOpenTeamOps}
              className="text-agent-ink-tertiary underline decoration-agent-line-subtle underline-offset-2 hover:text-agent-ink-primary"
            >
              Team Ops
            </button>
          )}
          <button
            type="button"
            onClick={onToggleBoard}
            aria-expanded={boardOpen}
            aria-controls="docked-swarm-board"
            className="inline-flex min-h-6 items-center gap-1 text-agent-ink-secondary hover:text-agent-ink-primary"
          >
            {boardOpen ? "Hide full board" : "Open full board"}
            {boardOpen ? (
              <ChevronUp className="size-3" aria-hidden="true" />
            ) : (
              <ChevronDown className="size-3" aria-hidden="true" />
            )}
          </button>
        </span>
      </div>
      <div id="docked-swarm-board">{boardOpen ? children : null}</div>
    </section>
  );
}

export default SwarmRunCard;
