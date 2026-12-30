"use client";

import { AlertTriangle, RefreshCw, ShieldCheck } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import {
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { Badge, Btn, EmptyState, Notice, SkeletonList, StatCard } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  fetchReliability,
  matrixHeadline,
  type ReliabilityMatrix,
  verdictTone,
} from "@/lib/reliability";
import { stampOr } from "@/lib/time";
import { followVisibility } from "@/lib/visibility";
import { SectionTabPanel } from "./SectionTabPanel";

/**
 * Live progress for the real-work validation matrix.
 *
 * The panel polls because the question it answers is a *changing* fact: a wave
 * of workloads is running somewhere else and the operator is watching it here.
 * A ten-second cadence matches the workspace vitals strip; the read is cheap and
 * bounded (a ledger, not a run log).
 *
 * Every state here has to stay distinguishable from a healthy one, because the
 * three failures this surface can hit all look like success if collapsed:
 *
 *   - the Gateway could not read the ledger -> a notice with the server's own
 *     reason, never an empty table that reads as "nothing to report";
 *   - the ledger is readable but holds nothing -> an empty state that says
 *     nothing has been validated yet;
 *   - a workload passed -> green, and only then.
 *
 * The page is navigated by domain (summary, workloads, ledger) so a long ledger
 * does not bury the headline counts, and every panel stays mounted when it is
 * hidden: the matrix is one live read shared by all three.
 */

/** Refresh cadence in ms. The matrix changes on a wave, not per frame. */
const POLL_MS = 10_000;

/** An absent measurement renders as this, never as `0`. */
const NOT_REPORTED = "--";

function when(iso: string | null): string {
  if (!iso) return NOT_REPORTED;
  // `stampOr` refuses `new Date("")`'s epoch; raw preserves a bad server stamp.
  return stampOr(iso, "raw") ?? iso;
}

function seconds(value: number | null): string {
  if (value === null) return NOT_REPORTED;
  if (value < 60) return `${Math.round(value)}s`;
  const minutes = Math.floor(value / 60);
  return `${minutes}m ${Math.round(value % 60)}s`;
}

function WorkloadRow({ workload }: { workload: ReliabilityMatrix["workloads"][number] }) {
  const tone = verdictTone(workload.verdict);
  return (
    <div
      className={`rounded-xl border border-border/60 bg-card px-3 py-2.5 ${tone.broken ? "border-l-2 border-l-agent-status-attention/70" : ""}`}
    >
      <div className="flex items-start gap-2.5 flex-wrap">
        <Badge tone={tone.tone} title={workload.detail ?? undefined}>
          {tone.label}
        </Badge>
        <span className="font-mono text-xs text-muted-foreground shrink-0">{workload.key}</span>
        <div className="flex-1 min-w-40">
          <p className="text-xs font-medium leading-snug">
            {workload.title ?? "Untitled workload"}
          </p>
          {workload.detail && (
            <p className="text-xs text-muted-foreground mt-0.5 break-words">{workload.detail}</p>
          )}
        </div>
      </div>
      <div className="flex flex-wrap gap-x-4 gap-y-1 mt-2 text-xs text-muted-foreground">
        {workload.kind && <span>kind: {workload.kind}</span>}
        <span>checked: {when(workload.checkedAt)}</span>
        <span>took: {seconds(workload.elapsedSeconds)}</span>
        {workload.model && <span>model: {workload.model}</span>}
        {workload.runId && <span>run: {workload.runId.slice(0, 8)}</span>}
      </div>
      {workload.serverError && (
        <p className="text-xs text-destructive/90 mt-1.5 break-words">
          <span className="font-medium">Gateway reported:</span> {workload.serverError}
        </p>
      )}
    </div>
  );
}

/** The page's real domains, in the order the tab strip shows them. */
type ValidationTab = "overview" | "workloads" | "ledger";

const VALIDATION_TABS: ReadonlyArray<{ id: ValidationTab; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "workloads", label: "Workloads" },
  { id: "ledger", label: "Ledger" },
];

export function ReliabilitySection() {
  const [matrix, setMatrix] = useState<ReliabilityMatrix | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<ValidationTab>("overview");

  const load = useCallback(async (initial = false) => {
    // Only the first read blanks the panel: a poll that failed must not wipe
    // the last known matrix and replace it with a spinner, which would read as
    // "state unknown" for a surface whose whole job is showing known state.
    if (initial) setLoading(true);
    try {
      setMatrix(await fetchReliability());
      setError(null);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    // External read: `loading` starts true, so the mount read needs no
    // synchronous setLoading; the effect only starts the first fetch and poll.
    void (async () => {
      await load();
    })();
    // The matrix is only useful on screen: the poll is cleared in a hidden
    // window and catches up when it is shown again.
    return followVisibility(
      () => window.setInterval(() => void load(), POLL_MS),
      () => {
        void load();
      },
    );
  }, [load]);

  const headline = matrix ? matrixHeadline(matrix) : null;
  const brokenRows = matrix
    ? matrix.workloads.filter((row) => verdictTone(row.verdict).broken)
    : [];

  const tabItems = VALIDATION_TABS.map((item) => ({
    id: item.id,
    label: item.label,
    // A count only appears once the ledger answered: an unread ledger is not
    // a measured zero.
    count:
      item.id === "workloads" && matrix !== null && matrix.reported
        ? matrix.workloads.length
        : null,
  }));

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => {
    const next = VALIDATION_TABS.find((item) => item.id === id);
    if (next) setTab(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Validation"
          description="Every row is a real task submitted to this Gateway, judged by whether its side effect actually happened -- not by the status code it returned."
          eyebrow="Real-work validation"
          actions={
            <Btn
              variant="ghost"
              onClick={() => void load(false)}
              ariaLabel="Refresh the validation matrix"
            >
              <RefreshCw className="size-3.5" />
              Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Validation domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
            />
          }
        />

        <StateBoundary
          loading={loading && !matrix}
          error={
            matrix === null && error
              ? `The validation matrix could not be read: ${error} This is a failed read, not an empty result.`
              : null
          }
          onRetry={() => void load(true)}
          skeleton={<SkeletonList rows={3} />}
        >
          {matrix && (
            <div className="space-y-4">
              {/* A failed poll keeps the last known matrix on screen, so the
                  failure is disclosed beside it instead of replacing it. */}
              {error && (
                <Notice
                  tone="warn"
                  message={`The last validation read failed: ${error} The matrix below is the last known state.`}
                />
              )}

              {/* An unread ledger is a page-wide fact: no domain can honestly
                  show rows or counts when the Gateway could not read it. */}
              {!matrix.reported && <Notice message={matrix.reasonText} />}

              {/* -- Overview ------------------------------------------ */}
              <SectionTabPanel label="Overview" active={tab === "overview"} className="space-y-4">
                <SettingsCard
                  title="Matrix summary"
                  description="What the last ledger read measured. An absent count reads 'not reported', never 0."
                >
                  <div className="space-y-3 py-3">
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                      <StatCard
                        label="workloads passed"
                        value={headline?.value ?? NOT_REPORTED}
                        sub={
                          headline?.tone === "gray"
                            ? "not a passing matrix"
                            : "evidence checks, not status codes"
                        }
                      />
                      <StatCard
                        label="recorded"
                        value={matrix.total === null ? "not reported" : String(matrix.total)}
                        sub={
                          matrix.truncated
                            ? `showing ${matrix.returned} of ${matrix.total}`
                            : "workloads in the ledger"
                        }
                      />
                      <StatCard
                        label="not passing"
                        value={matrix.broken === null ? "not reported" : String(matrix.broken)}
                        sub="failed, errored, or unverified"
                      />
                      <StatCard
                        label="last ledger read"
                        value={matrix.reported ? "reported" : "failed"}
                        sub={matrix.reason}
                      />
                    </div>
                    {matrix.reported && headline && (
                      <p className="text-xs text-muted-foreground">{headline.detail}</p>
                    )}
                  </div>
                </SettingsCard>
              </SectionTabPanel>

              {/* -- Workloads ----------------------------------------- */}
              <SectionTabPanel label="Workloads" active={tab === "workloads"} className="space-y-4">
                {brokenRows.length > 0 && (
                  <SettingsCard
                    title="Needs attention"
                    description="Every workload whose evidence check did not pass, named with the monitor's own verdict."
                  >
                    <div className="py-3">
                      <div className="rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 px-3 py-2.5">
                        <p className="text-xs font-medium flex items-center gap-1.5">
                          <AlertTriangle className="size-3.5 text-agent-status-attention" />
                          {brokenRows.length} workload{brokenRows.length === 1 ? "" : "s"} did not
                          pass
                        </p>
                        <ul className="mt-1.5 space-y-1 text-xs text-muted-foreground">
                          {brokenRows.map((row) => (
                            <li key={row.key} className="break-words">
                              <span className="font-mono">{row.key}</span>{" "}
                              {verdictTone(row.verdict).label}
                              {row.detail ? ` -- ${row.detail}` : ""}
                            </li>
                          ))}
                        </ul>
                      </div>
                    </div>
                  </SettingsCard>
                )}

                <SettingsCard
                  title="Recorded workloads"
                  description="Every workload in the ledger response, each with its verdict and the measurements behind it."
                >
                  <div className="space-y-3 py-3">
                    <StateBoundary
                      empty={matrix.reported && matrix.workloads.length === 0}
                      emptyState={
                        <EmptyState
                          title="No workloads have run yet"
                          hint="The ledger is readable but empty. Nothing has been validated, so nothing can be reported as passing."
                        />
                      }
                    >
                      <div className="space-y-2">
                        {matrix.workloads.map((row) => (
                          <WorkloadRow key={row.key} workload={row} />
                        ))}
                      </div>
                    </StateBoundary>

                    {matrix.truncated && (
                      <p className="text-xs text-muted-foreground">
                        Showing {matrix.returned} of {matrix.total} recorded workloads; the rest are
                        not displayed.
                      </p>
                    )}
                  </div>
                </SettingsCard>
              </SectionTabPanel>

              {/* -- Ledger -------------------------------------------- */}
              <SectionTabPanel label="Ledger" active={tab === "ledger"} className="space-y-4">
                <SettingsCard
                  title="Workload ledger"
                  description="The provenance of the matrix: where it was read, and whether that read succeeded."
                >
                  <SettingsRow
                    label="Read status"
                    description="A failed read accounts for nothing; it is not an empty ledger."
                  >
                    <Badge tone={matrix.reported ? "green" : "amber"}>
                      {matrix.reported ? "reported" : "failed"}
                    </Badge>
                  </SettingsRow>
                  <SettingsRow label="Reason" description="The Gateway's own words for this read.">
                    <span className="max-w-md text-right text-xs text-muted-foreground">
                      {matrix.reasonText}
                    </span>
                  </SettingsRow>
                  <SettingsRow
                    label="Rows returned"
                    description="How many workload rows this response carries."
                  >
                    <span className="text-xs">
                      {matrix.returned}
                      {matrix.total !== null ? ` of ${matrix.total}` : ""}
                    </span>
                  </SettingsRow>
                  <p className="text-xs text-muted-foreground flex items-center gap-1.5 break-all py-3">
                    <ShieldCheck className="size-3 shrink-0" />
                    Ledger: {matrix.ledgerPath ?? NOT_REPORTED}
                  </p>
                </SettingsCard>
              </SectionTabPanel>
            </div>
          )}
        </StateBoundary>
      </div>
    </div>
  );
}
