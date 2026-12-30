"use client";

/**
 * Bot Evolution panel — the self-improvement ledger.
 *
 * One place where the bot's growth is visible and governed: propose an
 * evolution (the engine drafts from measured performance, events and inbox),
 * review pending soul proposals (approve applies the soul through the normal
 * journaled path; reject records the decision), and read the soul revision
 * timeline. A bot never rewrites its own soul without an operator decision
 * here.
 */

import { useCallback, useEffect, useState } from "react";

import { Btn, inputCls } from "@/components/ui";
import { apiFetch } from "@/lib/api-client";
import { asRecord, text } from "@/lib/api-envelope";
import { errMsg } from "@/lib/http";

import {
  type LedgerRead,
  ledgerIsEmpty,
  ledgerRead,
  parseEvidence,
  proposalRows,
  revisionRows,
  type SoulProposal,
  type SoulRevision,
} from "./evolution-read";

async function jsonGet(path: string): Promise<unknown> {
  const res = await apiFetch(path);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

async function jsonPost(path: string, body: unknown): Promise<unknown> {
  const res = await apiFetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });
  if (!res.ok) {
    let detail = `HTTP ${res.status}`;
    try {
      const parsed: unknown = await res.json();
      const record = asRecord(parsed) ?? {};
      detail = text(record["detail"] ?? record["error"], detail);
    } catch {
      // keep the status-only reason
    }
    throw new Error(detail);
  }
  return res.json();
}

export function BotEvolutionPanel({ name, onChanged }: { name: string; onChanged?: () => void }) {
  // Each ledger read keeps its own answer: a failed proposals read must not
  // render as "no proposals" while the revision timeline below it is healthy.
  const [proposalsRead, setProposalsRead] = useState<LedgerRead<SoulProposal>>({
    rows: null,
    error: null,
  });
  const [revisionsRead, setRevisionsRead] = useState<LedgerRead<SoulRevision>>({
    rows: null,
    error: null,
  });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [reviewNote, setReviewNote] = useState<Record<string, string>>({});

  const readLedgers = useCallback(async () => {
    const enc = encodeURIComponent(name);
    const [proposalsRes, revisionsRes] = await Promise.allSettled([
      jsonGet(`/bots/${enc}/profile/proposals?limit=50`).then(proposalRows),
      jsonGet(`/bots/${enc}/profile/revisions?limit=50`).then(revisionRows),
    ]);
    return {
      proposals: ledgerRead(proposalsRes),
      revisions: ledgerRead(revisionsRes),
    };
  }, [name]);

  const applyLedgers = useCallback(
    (next: { proposals: LedgerRead<SoulProposal>; revisions: LedgerRead<SoulRevision> }) => {
      setProposalsRead(next.proposals);
      setRevisionsRead(next.revisions);
      setLoading(false);
    },
    [],
  );

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    applyLedgers(await readLedgers());
  }, [readLedgers, applyLedgers]);

  useEffect(() => {
    let live = true;
    readLedgers()
      .then((next) => {
        if (live) applyLedgers(next);
      })
      .catch((err: unknown) => {
        if (live) setError(errMsg(err));
      });
    return () => {
      live = false;
    };
  }, [readLedgers, applyLedgers]);

  const propose = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      await jsonPost(`/bots/${encodeURIComponent(name)}/evolve`, {});
      await load();
      onChanged?.();
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  }, [name, load, onChanged]);

  const review = useCallback(
    async (proposalId: string, approve: boolean) => {
      setBusy(true);
      setError(null);
      try {
        await jsonPost(
          `/bots/${encodeURIComponent(name)}/profile/proposals/${encodeURIComponent(proposalId)}/review`,
          { approve, ...(reviewNote[proposalId] ? { note: reviewNote[proposalId] } : {}) },
        );
        await load();
        onChanged?.();
      } catch (err) {
        setError(errMsg(err));
      } finally {
        setBusy(false);
      }
    },
    [name, load, onChanged, reviewNote],
  );

  const proposals = proposalsRead.rows ?? [];
  const revisions = revisionsRead.rows ?? [];
  const pending = proposals.filter((proposal) => proposal.state === "pending");
  const decided = proposals.filter((proposal) => proposal.state !== "pending");
  // "Nothing here" is only sayable when both reads answered. A failed read is
  // unknown, and printing the empty sentence over it would close the question.
  const ledgerEmpty = ledgerIsEmpty(proposalsRead, revisionsRead);

  return (
    <section className="space-y-2">
      <div className="flex items-center gap-2 flex-wrap">
        <h3 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          Evolution ledger
        </h3>
        <span className="flex-1" />
        <Btn onClick={() => void propose()} disabled={busy}>
          {busy ? "Drafting…" : "Propose evolution"}
        </Btn>
      </div>
      <p className="text-xs text-muted-foreground">
        The engine drafts a soul revision from the bot&apos;s measured runs, events and inbox.
        Approval applies it as a journaled soul revision — a bot never rewrites its own soul without
        a decision here.
      </p>

      {error && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          {error}
        </p>
      )}
      {loading && <p className="text-xs text-muted-foreground">Reading the ledger…</p>}

      {proposalsRead.error && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          Soul proposals could not be read: <span className="font-mono">{proposalsRead.error}</span>
          . The proposal list is unknown, not empty.
        </p>
      )}
      {revisionsRead.error && (
        <p
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
          role="alert"
        >
          Soul revisions could not be read: <span className="font-mono">{revisionsRead.error}</span>
          . The timeline is unknown, not empty.
        </p>
      )}

      {!loading && ledgerEmpty && (
        <p className="text-xs text-muted-foreground">
          No proposals yet — propose the first evolution after the bot has some work behind it.
        </p>
      )}

      {pending.map((proposal, index) => {
        const evidence = parseEvidence(proposal.evidence);
        const canReview = proposal.id !== "";
        return (
          <div
            key={`${proposal.id || "pending-without-id"}-${index}`}
            className="rounded-xl border border-primary/40 bg-primary/5 p-2.5 space-y-1.5"
          >
            <p className="text-xs font-semibold">
              Pending soul proposal · by {proposal.proposer ?? "proposer not reported"} ·{" "}
              {proposal.base_version === null
                ? "base version not reported"
                : `base v${proposal.base_version}`}
            </p>
            <p className="text-xs text-muted-foreground">{proposal.rationale}</p>
            {evidence.runs !== null && (
              <p className="text-xs text-muted-foreground">
                measured: {evidence.runs} run(s)
                {evidence.errors !== null ? ` · ${evidence.errors} error/fail event(s)` : ""}
              </p>
            )}
            {evidence.suggestedSkills.length > 0 && (
              <p className="text-xs text-muted-foreground">
                suggested skills: {evidence.suggestedSkills.join(", ")}
              </p>
            )}
            <details className="text-xs">
              <summary className="cursor-pointer text-muted-foreground">proposed soul</summary>
              <pre className="mt-1 whitespace-pre-wrap break-words rounded bg-muted/40 p-2 max-h-40 overflow-y-auto">
                {proposal.proposed_soul ?? "(none — approval applies no soul change)"}
              </pre>
            </details>
            <input
              value={reviewNote[proposal.id] ?? ""}
              onChange={(e) =>
                setReviewNote((prev) => ({ ...prev, [proposal.id]: e.target.value }))
              }
              placeholder="Review note (optional)"
              className={`${inputCls} text-xs`}
              aria-label="Review note"
              disabled={!canReview}
            />
            <div className="flex items-center gap-2">
              <Btn
                onClick={() => void review(proposal.id, true)}
                disabled={busy || !canReview}
                title={
                  canReview
                    ? undefined
                    : "The Gateway did not report this proposal's id, so it cannot be reviewed."
                }
              >
                Approve &amp; apply
              </Btn>
              <Btn
                variant="ghost"
                onClick={() => void review(proposal.id, false)}
                disabled={busy || !canReview}
              >
                Reject
              </Btn>
            </div>
          </div>
        );
      })}

      {decided.map((proposal, index) => (
        <div
          key={`${proposal.id || "decided-without-id"}-${index}`}
          className="rounded-xl border border-border/60 p-2 space-y-0.5"
        >
          <p className="text-xs font-semibold">
            {proposal.state === "approved"
              ? "✅ Approved"
              : proposal.state === "rejected"
                ? "❌ Rejected"
                : `State: ${proposal.state ?? "not reported"}`}{" "}
            · by {proposal.proposer ?? "proposer not reported"}
            {proposal.reviewer ? ` · reviewed by ${proposal.reviewer}` : ""}
          </p>
          <p className="text-xs text-muted-foreground line-clamp-2">{proposal.rationale}</p>
        </div>
      ))}

      {revisions.length > 0 && (
        <div className="rounded-xl border border-border/60 bg-card/40 p-2.5">
          <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
            Soul revision timeline
          </p>
          <ol className="mt-1 space-y-0.5">
            {[...revisions].reverse().map((revision, index) => (
              <li key={revision.revision ?? `revision-${index}`} className="text-xs flex gap-2">
                <span className="font-mono shrink-0">
                  {revision.revision === null ? "revision not reported" : `v${revision.revision}`}
                </span>
                <span className="text-muted-foreground">
                  {revision.source} by {revision.author}
                  {revision.note ? ` — ${revision.note}` : ""}
                  {` · ${readableStamp(revision.created_at)}`}
                </span>
              </li>
            ))}
          </ol>
        </div>
      )}
    </section>
  );
}

/** A server timestamp for display: unparsable text stays verbatim, absent is named. */
function readableStamp(value: string): string {
  if (value.trim() === "") return "time not reported";
  const parsed = new Date(value);
  return Number.isNaN(parsed.getTime()) ? value : parsed.toLocaleString();
}
