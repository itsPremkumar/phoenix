"use client";

// One poll, rendered the same way in the transcript and in the Polls tab.
//
// The card states the question, every option with its bar, count and rounded
// percentage, which option the operator chose, the open/closed status and the
// total votes. An open poll offers a vote per option and a confirmed close; a
// closed poll is results-only. Its own busy and error state is local, so a
// failed vote on one card never blanks the list or the transcript around it.

import { useState } from "react";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Badge, Btn } from "@/components/ui";
import { OPERATOR, type RoomPoll } from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { pollCardView, type PollOptionRow } from "./poll-card";

export function PollCard(props: {
  poll: RoomPoll;
  voter?: string | undefined;
  /** Vote for one option; a rejection is shown inline on this card. */
  onVote: (choice: number) => Promise<void>;
  /** Close the poll; a rejection is shown by the confirm dialog. */
  onClose: () => Promise<void>;
  className?: string | undefined;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirmClose, setConfirmClose] = useState(false);
  const view = pollCardView(props.poll, props.voter ?? OPERATOR);

  const vote = async (choice: number) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await props.onVote(choice);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <article
      data-poll-id={props.poll.id}
      data-poll-status={view.status}
      aria-label={`Poll: ${props.poll.question}`}
      aria-busy={busy}
      className={`rounded-xl border border-border/60 bg-card/50 p-3 space-y-2 ${props.className ?? ""}`}
    >
      <header className="flex items-start gap-2">
        <p className="min-w-0 flex-1 text-xs font-bold break-words">
          {props.poll.question}
        </p>
        <Badge tone={view.open ? "blue" : "gray"}>{view.status}</Badge>
      </header>

      {view.rows.length === 0 ? (
        <p role="alert" className="text-xs text-destructive">
          This poll reported no options, so there is nothing to vote on.
        </p>
      ) : (
        <ul className="space-y-1.5">
          {view.rows.map((row) =>
            view.open ? (
              <li key={row.index}>
                <button
                  type="button"
                  data-poll-vote={row.index}
                  aria-pressed={row.mine}
                  disabled={busy}
                  onClick={() => void vote(row.index)}
                  className={`w-full rounded-lg border px-2 py-1.5 text-left transition-colors dur-fast hover:bg-muted/50 disabled:opacity-50 cursor-pointer ${
                    row.mine ? "border-primary/60 bg-primary/10" : "border-border/50"
                  }`}
                >
                  <PollOptionBody row={row} />
                </button>
              </li>
            ) : (
              <li
                key={row.index}
                data-poll-result={row.index}
                className={`rounded-lg border px-2 py-1.5 ${
                  row.mine ? "border-primary/60 bg-primary/10" : "border-border/50"
                }`}
              >
                <PollOptionBody row={row} />
              </li>
            ),
          )}
        </ul>
      )}

      {error && (
        <p
          role="alert"
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-2 py-1.5 text-xs text-destructive"
        >
          {error}
        </p>
      )}

      <footer className="flex items-center gap-2 border-t border-border/40 pt-2">
        <span className="text-xs text-muted-foreground">
          {view.total} vote{view.total === 1 ? "" : "s"}
        </span>
        <span className="flex-1" />
        {view.open && (
          <Btn
            variant="ghost"
            disabled={busy}
            onClick={() => setConfirmClose(true)}
          >
            Close poll
          </Btn>
        )}
        {!view.open && (
          <span className="text-xs text-muted-foreground">
            Closed - results only
          </span>
        )}
      </footer>

      <ConfirmDialog
        open={confirmClose}
        onCancel={() => setConfirmClose(false)}
        onConfirm={async () => {
          await props.onClose();
          setConfirmClose(false);
        }}
        title="Close this poll?"
        description="Voting stops and the results stay visible. This cannot be undone."
        confirmLabel="Close poll"
        destructive
      />
    </article>
  );
}

/** The shared row body: label, own-vote mark, count, percentage and bar. */
function PollOptionBody({ row }: { row: PollOptionRow }) {
  return (
    <>
      <span className="flex items-baseline justify-between gap-2 text-xs">
        <span className="min-w-0 truncate">
          {row.label}
          {row.mine && (
            <span className="ml-1 font-semibold text-primary">your vote</span>
          )}
        </span>
        <span className="shrink-0 text-muted-foreground">
          <span data-poll-count={row.count}>{row.count}</span> ·{" "}
          <span data-poll-percent={row.percent}>{row.percent}%</span>
        </span>
      </span>
      <span
        data-poll-bar
        className="mt-1 block h-1.5 rounded-full bg-muted"
        aria-hidden="true"
      >
        <span
          className={`block h-full rounded-full ${
            row.mine ? "bg-agent-status-online" : "bg-primary"
          }`}
          style={{ width: `${row.percent}%` }}
        />
      </span>
    </>
  );
}
