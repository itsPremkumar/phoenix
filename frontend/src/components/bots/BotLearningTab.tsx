"use client";

/**
 * The Learning tab's bot-learning ledger panel.
 *
 * Renders the bot-keyed learning routes from
 * `crates/hosts/phoenix-api-evolution/src/evolution/bot_learning.rs`:
 *
 *   GET  /api/bots/{bot_id}/learning/proposals
 *   GET  /api/bots/{bot_id}/learning/timeline
 *   GET  /api/bots/{bot_id}/learning/ledger
 *   POST /api/bots/{bot_id}/learning/proposals/{proposal_id}/evaluate
 *   POST /api/bots/{bot_id}/learning/proposals/{proposal_id}/promote
 *   POST /api/bots/{bot_id}/learning/rollback
 *
 * The ledger is partitioned by bot record id, so this panel needs the id the
 * profile read reported - never the bot's name, which is a different key.
 *
 * Honesty rules:
 *   - each read is independent: a failed timeline must not blank a healthy
 *     proposal list, and a failed read is a failure with a Retry - never an
 *     empty ledger;
 *   - a count the server sent is shown beside the rows it listed, and a page
 *     of exactly the read limit is marked as a cap, not as the whole ledger;
 *   - a transition's outcome is only ever the server's: a refused promote
 *     (an un-evaluated proposal is a 409) is painted as the refusal it is.
 */

import { useState } from "react";

import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Btn, inputCls } from "@/components/ui";
import {
  type BotLearningProposal,
  type BotLearningRevision,
  type BotLearningTimelineEvent,
  evaluateBotLearningProposal,
  fetchBotLearningLedger,
  fetchBotLearningProposals,
  fetchBotLearningTimeline,
  LEARNING_READ_LIMIT,
  promoteBotLearningProposal,
  rollbackBotLearningRevision,
  type TypedFailure,
  typedFailure,
} from "@/lib/bot-detail";
import { useAsyncRead } from "@/lib/use-async-read";

import {
  ListState,
  Notice,
  Row,
  Section,
  sectionReadState,
  VerbatimBadge,
} from "./detail-primitives";
import { AgentHubCard, SECTION_TITLES } from "./hub";

/**
 * The routes this panel renders, named once. The bot id is the path key, so
 * the sentence says `{bot_id}` rather than a name that would read as the key.
 */
const LEARNING_SOURCE = "GET /api/bots/{bot_id}/learning/proposals · /timeline · /ledger";

function LearningListCountNotice({
  count,
  rows,
  singular,
  plural,
  reportedQualifier = "reported",
  listLabel,
  cappedRemainder,
}: {
  count: number | null;
  rows: readonly unknown[] | null;
  singular: string;
  plural: string;
  reportedQualifier?: string;
  listLabel: string;
  cappedRemainder: string;
}) {
  return (
    <p className="text-xs text-muted-foreground">
      {count === null
        ? `The server sent no ${singular} count.`
        : `${count} ${count === 1 ? singular : plural} ${reportedQualifier}.`}
      {rows !== null && count !== null && count !== rows.length
        ? ` The count and the ${rows.length} listed row${rows.length === 1 ? "" : "s"} disagree; both are shown as sent.`
        : ""}
      {rows !== null && rows.length === LEARNING_READ_LIMIT
        ? ` The ${listLabel} is capped at the read limit of ${LEARNING_READ_LIMIT}; ${cappedRemainder}.`
        : ""}
    </p>
  );
}

/** The proposal states this build knows how to colour; anything else stays verbatim. */
const KNOWN_LEARNING_STATES: readonly string[] = ["pending", "evaluated", "rejected", "promoted"];

/**
 * A state chip for the server's state word.
 *
 * Known states get a tone; a state this build has never heard of is shown
 * verbatim with a marker rather than snapped to a colour it did not earn.
 */
function LearningStateChip({ state }: { state: string | null }) {
  if (state === null) {
    return <span className="text-xs italic text-muted-foreground">state not reported</span>;
  }
  const tone =
    state === "promoted"
      ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
      : state === "rejected"
        ? "border-destructive/40 bg-destructive/10 text-destructive"
        : state === "evaluated"
          ? "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention"
          : "border-border/60 bg-muted/40 text-muted-foreground";
  const known = KNOWN_LEARNING_STATES.includes(state);
  return (
    <span className={`rounded-full border px-1.5 py-0.5 text-xs font-medium ${tone}`}>
      {state}
      {known ? null : <span className="ml-1 opacity-70">(unknown to this build)</span>}
    </span>
  );
}

/** One proposal: state, evidence, stored verdict, body and the two transitions. */
function ProposalCard({
  proposal,
  busy,
  onEvaluate,
  onPromote,
}: {
  proposal: BotLearningProposal;
  busy: boolean;
  onEvaluate: (
    proposal: BotLearningProposal,
    verdict: { score: number; passed: boolean; reasons: string },
  ) => void;
  onPromote: (proposal: BotLearningProposal) => void;
}) {
  const [score, setScore] = useState("");
  const [passed, setPassed] = useState(false);
  const [reasons, setReasons] = useState("");
  const parsedScore = Number(score);
  const canEvaluate = score.trim() !== "" && Number.isFinite(parsedScore);
  const evaluation = proposal.evaluation;

  return (
    <li className="space-y-1.5 rounded-lg border border-border/60 p-2 text-xs">
      <div className="flex flex-wrap items-center gap-1.5">
        <LearningStateChip state={proposal.state} />
        <span className="font-medium">{proposal.name ?? "(skill not reported)"}</span>
        <span className="font-mono text-muted-foreground">
          {proposal.id ?? "(id not reported)"}
        </span>
      </div>

      {(proposal.confidence !== null || proposal.salience !== null) && (
        <p className="text-muted-foreground">
          {proposal.confidence === null ? "" : `confidence ${proposal.confidence}`}
          {proposal.confidence !== null && proposal.salience !== null ? " · " : ""}
          {proposal.salience === null ? "" : `salience ${proposal.salience}`}
        </p>
      )}

      {proposal.evidence === null ? (
        <p className="italic text-muted-foreground">No evidence was attached to this proposal.</p>
      ) : (
        <p className="text-muted-foreground">
          <span className="font-medium">Evidence:</span> {proposal.evidence}
        </p>
      )}

      {evaluation === null ? (
        <p className="italic text-muted-foreground">
          Not evaluated yet - the server has stored no verdict.
        </p>
      ) : (
        <div>
          <Row
            label="Evaluation score"
            value={evaluation.score === null ? null : String(evaluation.score)}
          />
          <Row
            label="Evaluation passed"
            value={evaluation.passed === null ? null : evaluation.passed ? "yes" : "no"}
          />
          <Row label="Evaluation reasons" value={evaluation.reasons} />
        </div>
      )}

      {proposal.body !== null && (
        <details>
          <summary className="cursor-pointer text-muted-foreground">proposed skill body</summary>
          <div className="mt-1 max-h-40 overflow-y-auto whitespace-pre-wrap break-words rounded bg-muted/40 p-2 font-mono">
            {proposal.body}
          </div>
        </details>
      )}

      <div className="flex flex-wrap items-end gap-1.5 border-t border-border/40 pt-1.5">
        <label className="flex flex-col gap-0.5">
          <span className="text-muted-foreground">score</span>
          <input
            className={`${inputCls} w-20 text-xs`}
            value={score}
            onChange={(event) => setScore(event.target.value)}
            inputMode="decimal"
            aria-label={`Evaluation score for ${proposal.id ?? "the proposal"}`}
            disabled={busy}
          />
        </label>
        <label className="flex items-center gap-1 pb-2 text-muted-foreground">
          <input
            type="checkbox"
            checked={passed}
            onChange={(event) => setPassed(event.target.checked)}
            disabled={busy}
          />
          passed
        </label>
        <label className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="text-muted-foreground">reasons</span>
          <input
            className={`${inputCls} text-xs`}
            value={reasons}
            onChange={(event) => setReasons(event.target.value)}
            aria-label="Evaluation reasons"
            disabled={busy}
          />
        </label>
        <Btn
          variant="ghost"
          disabled={busy || !canEvaluate}
          title={
            canEvaluate
              ? undefined
              : "A finite score is required before the server can store a verdict."
          }
          onClick={() =>
            onEvaluate(proposal, { score: parsedScore, passed, reasons: reasons.trim() })
          }
        >
          Evaluate
        </Btn>
        <Btn
          variant="ghost"
          disabled={busy}
          title={
            proposal.state === "evaluated"
              ? "Promote the evaluated proposal into an active revision."
              : "The server refuses promotion unless the proposal has passed evaluation - it will answer with its own reason."
          }
          onClick={() => onPromote(proposal)}
        >
          Promote
        </Btn>
      </div>
    </li>
  );
}

/** One timeline entry: state, actor, time, the server's outcome and its keys. */
function TimelineRow({ event }: { event: BotLearningTimelineEvent }) {
  const keys = [
    event.skill,
    event.revision === null ? null : `v${event.revision}`,
    event.proposal_id,
  ]
    .filter((part): part is string => part !== null && part !== "")
    .join(" · ");
  return (
    <li className="rounded-lg border border-border/60 p-2 text-xs">
      <div className="flex flex-wrap items-center gap-1.5">
        <LearningStateChip state={event.state} />
        <span className="font-medium">{event.actor ?? "actor not reported"}</span>
        <span className="text-muted-foreground">{event.at ?? "time not reported"}</span>
      </div>
      <p className="mt-1">{event.outcome ?? "outcome not reported"}</p>
      {keys !== "" && <p className="mt-0.5 font-mono text-muted-foreground">{keys}</p>}
    </li>
  );
}

export function BotLearningTab({ botId }: { botId: string | null }) {
  // One read per route, each with its own state: a failed timeline must not
  // blank a healthy proposal list.
  const proposals = useAsyncRead({
    load: () => fetchBotLearningProposals(botId ?? ""),
    deps: [botId],
    enabled: botId !== null,
  });
  const timeline = useAsyncRead({
    load: () => fetchBotLearningTimeline(botId ?? ""),
    deps: [botId],
    enabled: botId !== null,
  });
  const ledger = useAsyncRead({
    load: () => fetchBotLearningLedger(botId ?? ""),
    deps: [botId],
    enabled: botId !== null,
  });

  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<TypedFailure | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [rollbackTarget, setRollbackTarget] = useState<BotLearningRevision | null>(null);

  const readAll = () => {
    proposals.reload();
    timeline.reload();
    ledger.reload();
  };

  const act = async (key: string, action: () => Promise<string>) => {
    if (busy !== null) return;
    setBusy(key);
    setFailure(null);
    setNotice(null);
    try {
      setNotice(await action());
      readAll();
    } catch (err) {
      setFailure(typedFailure(err));
    } finally {
      setBusy(null);
    }
  };

  const evaluate = (
    proposal: BotLearningProposal,
    verdict: { score: number; passed: boolean; reasons: string },
  ) => {
    const proposalId = proposal.id;
    if (botId === null || proposalId === null) return;
    void act(`evaluate:${proposalId}`, async () => {
      const stored = await evaluateBotLearningProposal(botId, proposalId, verdict);
      return `Evaluation stored: ${stored.state ?? "state not reported"} (score ${
        stored.evaluation?.score ?? "not reported"
      }).`;
    });
  };

  const promote = (proposal: BotLearningProposal) => {
    const proposalId = proposal.id;
    if (botId === null || proposalId === null) return;
    void act(`promote:${proposalId}`, async () => {
      const revision = await promoteBotLearningProposal(botId, proposalId);
      return `Promoted: revision ${revision.version ?? "not reported"} of ${revision.name ?? "the skill"} is active.`;
    });
  };

  const runRollback = async () => {
    if (botId === null || rollbackTarget === null) return;
    const skill = rollbackTarget.name;
    const version = rollbackTarget.version;
    if (skill === null || version === null) return;
    setFailure(null);
    setNotice(null);
    try {
      const revision = await rollbackBotLearningRevision(botId, skill, version);
      setRollbackTarget(null);
      setNotice(
        `Rolled back: revision ${revision.rolled_back_from ?? version} restored as revision ${
          revision.version ?? "not reported"
        }.`,
      );
      readAll();
    } catch (err) {
      setFailure(typedFailure(err));
      // Rethrow: the ConfirmDialog stays open with the server's reason
      // instead of closing as if the rollback had succeeded.
      throw err;
    }
  };

  if (botId === null) {
    return (
      <AgentHubCard title={SECTION_TITLES.learningLedger}>
        <p className="text-sm text-muted-foreground">
          not reported - the profile read returned no record id, so this bot&apos;s learning
          partition cannot be addressed.
        </p>
      </AgentHubCard>
    );
  }

  return (
    <AgentHubCard title={SECTION_TITLES.learningLedger}>
      <p className="mb-3 text-xs text-muted-foreground">
        From <span className="font-mono">{LEARNING_SOURCE}</span>. Every row is this bot&apos;s own
        partition; a transition the server refused is shown as a refusal, never as applied.
      </p>

      {notice !== null && <Notice tone="good">{notice}</Notice>}
      {failure !== null && (
        <p
          role="alert"
          className="rounded-lg border border-destructive/40 bg-destructive/5 px-3 py-2 text-xs text-destructive"
        >
          The Gateway refused the transition
          {failure.status === null ? "" : ` (HTTP ${failure.status})`}:{" "}
          <span className="font-mono">{failure.message}</span>. Nothing was applied.
        </p>
      )}

      <div className="mt-3 space-y-4">
        {/* ---- Proposals ------------------------------------------------ */}
        <Section
          title={SECTION_TITLES.learningProposals}
          state={sectionReadState(proposals.read)}
          action={
            proposals.read.state === "error" ? (
              <Btn variant="ghost" onClick={() => proposals.reload()}>
                Retry
              </Btn>
            ) : null
          }
        >
          {(value) => {
            const rows = value.proposals;
            const count = value.count;
            return (
              <div className="space-y-3">
                <LearningListCountNotice
                  count={count}
                  rows={rows}
                  singular="proposal"
                  plural="proposals"
                  listLabel="list"
                  cappedRemainder="older proposals may exist"
                />
                <ListState
                  list={rows}
                  noListText="The Gateway sent no proposal list, so the ledger is unknown rather than empty."
                  emptyText={`No proposal has been recorded for this bot. Source: ${LEARNING_SOURCE}.`}
                >
                  {(items) => (
                    <ul className="space-y-2">
                      {items.map((proposal, index) => (
                        <ProposalCard
                          key={proposal.id ?? `proposal-${index}`}
                          proposal={proposal}
                          busy={busy !== null}
                          onEvaluate={evaluate}
                          onPromote={promote}
                        />
                      ))}
                    </ul>
                  )}
                </ListState>
              </div>
            );
          }}
        </Section>

        {/* ---- Revisions and active versions ---------------------------- */}
        <Section
          title={SECTION_TITLES.learningRevisions}
          state={sectionReadState(ledger.read)}
          action={
            ledger.read.state === "error" ? (
              <Btn variant="ghost" onClick={() => ledger.reload()}>
                Retry
              </Btn>
            ) : null
          }
        >
          {(value) => (
            <div className="space-y-4">
              <div>
                <p className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                  Active versions
                </p>
                <ListState
                  list={value.active}
                  noListText="The ledger sent no active-version map, so which revision is active is unknown."
                  emptyText="No revision is active for this bot."
                >
                  {(rows) => (
                    <ul className="space-y-1.5">
                      {rows.map((row) => (
                        <li
                          key={row.skill}
                          className="rounded-lg border border-border/60 p-2 text-xs"
                        >
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="font-medium">{row.skill}</span>
                            <VerbatimBadge
                              value={row.version === null ? null : `v${row.version}`}
                              empty="version not reported"
                            />
                          </div>
                          {row.body !== null && (
                            <details className="mt-1">
                              <summary className="cursor-pointer text-muted-foreground">
                                active body
                              </summary>
                              <div className="mt-1 max-h-40 overflow-y-auto whitespace-pre-wrap break-words rounded bg-muted/40 p-2 font-mono">
                                {row.body}
                              </div>
                            </details>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </ListState>
              </div>

              <div>
                <p className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                  Revisions
                </p>
                <ListState
                  list={value.revisions}
                  noListText="The ledger sent no revision list, so the revision history is unknown rather than empty."
                  emptyText={`No revision has been recorded for this bot. Source: ${LEARNING_SOURCE}.`}
                >
                  {(rows) => (
                    <ul className="space-y-1.5">
                      {[...rows].reverse().map((revision, index) => {
                        const activeVersion =
                          (value.active ?? []).find((row) => row.skill === revision.name)
                            ?.version ?? null;
                        const isActive =
                          activeVersion !== null && activeVersion === revision.version;
                        const canRollback = revision.name !== null && revision.version !== null;
                        return (
                          <li
                            key={revision.id ?? `revision-${index}`}
                            className="rounded-lg border border-border/60 p-2 text-xs"
                          >
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span className="font-medium">
                                {revision.name ?? "(skill not reported)"}
                              </span>
                              <VerbatimBadge
                                value={revision.version === null ? null : `v${revision.version}`}
                                empty="version not reported"
                              />
                              {isActive && (
                                <span className="rounded-full border border-agent-status-online/40 bg-agent-status-online/10 px-1.5 py-0.5 text-agent-status-online">
                                  active
                                </span>
                              )}
                              {revision.rolled_back_from !== null && (
                                <span className="rounded-full border border-border/60 bg-muted/40 px-1.5 py-0.5 text-muted-foreground">
                                  restored revision {revision.rolled_back_from}
                                </span>
                              )}
                              <span className="font-mono text-muted-foreground">
                                {revision.id ?? "(id not reported)"}
                              </span>
                              <span className="flex-1" />
                              <Btn
                                variant="ghost"
                                disabled={busy !== null || !canRollback || isActive}
                                title={
                                  isActive
                                    ? "This revision is already active."
                                    : canRollback
                                      ? "Restore this revision as a new active revision."
                                      : "The server did not report the skill and version a rollback needs."
                                }
                                onClick={() => setRollbackTarget(revision)}
                              >
                                Rollback
                              </Btn>
                            </div>
                            <p className="mt-0.5 text-muted-foreground">
                              from proposal{" "}
                              <span className="font-mono">
                                {revision.proposal_id ?? "not reported"}
                              </span>
                            </p>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </ListState>
              </div>
            </div>
          )}
        </Section>

        {/* ---- Timeline ------------------------------------------------- */}
        <Section
          title={SECTION_TITLES.learningTimeline}
          state={sectionReadState(timeline.read)}
          action={
            timeline.read.state === "error" ? (
              <Btn variant="ghost" onClick={() => timeline.reload()}>
                Retry
              </Btn>
            ) : null
          }
        >
          {(value) => {
            const rows = value.events;
            const count = value.count;
            return (
              <div className="space-y-3">
                <LearningListCountNotice
                  count={count}
                  rows={rows}
                  singular="event"
                  plural="events"
                  reportedQualifier="reported, newest first"
                  listLabel="timeline"
                  cappedRemainder="more events may exist"
                />
                <ListState
                  list={rows}
                  noListText="The Gateway sent no timeline, so the bot's learning history is unknown rather than empty."
                  emptyText={`No learning event has been recorded for this bot. Source: ${LEARNING_SOURCE}.`}
                >
                  {(items) => (
                    <ul className="space-y-1.5">
                      {[...items].reverse().map((event, index) => (
                        <TimelineRow key={`${event.at ?? "event"}-${index}`} event={event} />
                      ))}
                    </ul>
                  )}
                </ListState>
              </div>
            );
          }}
        </Section>
      </div>

      <ConfirmDialog
        open={rollbackTarget !== null}
        title="Roll back this revision?"
        description="The server appends a new active revision carrying this revision's body. Earlier revisions are kept."
        confirmLabel="Roll back"
        onCancel={() => setRollbackTarget(null)}
        onConfirm={runRollback}
      />
    </AgentHubCard>
  );
}
