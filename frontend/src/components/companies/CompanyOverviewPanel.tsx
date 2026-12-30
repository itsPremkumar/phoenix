import { type ReactElement, useState } from "react";

import { healthLabel, type Overview } from "@/lib/company";
import { CompanyOrgChart } from "./CompanyOrgChart";
import { Chip, CompanyCard, FactRow, MeasuredCount, Tile } from "./company-state";
import { CompanyTabPanel, CompanyTabs } from "./company-tabs";

/** The overview's domains, in reading order. */
const OVERVIEW_TABS = [
  { id: "charter", label: "Charter" },
  { id: "organization", label: "Organization" },
  { id: "metrics", label: "Metrics" },
  { id: "objectives", label: "Objectives" },
  { id: "events", label: "Recent events" },
] as const;

type OverviewView = (typeof OVERVIEW_TABS)[number]["id"];

interface TimelineEvent {
  id: string;
  at: number | null;
  label: string;
}

/** Everything the overview knows happened, newest first, without inventing times. */
function recentEvents(data: Overview): TimelineEvent[] {
  const events: TimelineEvent[] = [];
  data.loop.recent_outcomes.forEach((outcome, index) => {
    events.push({ id: `outcome-${index}`, at: null, label: `Loop outcome: ${outcome}` });
  });
  for (const [ritual, at] of Object.entries(data.rituals.last_ritual_at)) {
    events.push({
      id: `ritual-${ritual}`,
      at: typeof at === "number" && at > 0 ? at : null,
      label: `Ritual ran: ${ritual}`,
    });
  }
  for (const approval of data.approvals.slice(0, 6)) {
    events.push({
      id: `approval-${approval.approval_id}`,
      at: approval.requested_at > 0 ? approval.requested_at : null,
      label: `${approval.status}: ${approval.title}`,
    });
  }
  return events.sort((left, right) => (right.at ?? 0) - (left.at ?? 0)).slice(0, 8);
}

function objectiveTone(status: string): "attention" | "online" | "neutral" {
  if (status === "at_risk") return "attention";
  if (status === "achieved") return "online";
  return "neutral";
}

function formatTime(at: number | null): string {
  if (at === null) return "time not reported";
  return new Date(at * 1000).toLocaleString();
}

/**
 * The company's Overview tab: who it is, how it is organised, what it measured,
 * and what happened recently.
 *
 * Every figure comes from the one overview read. A number the server did not
 * send stays `null` through `MeasuredCount` ("not reported"); a failed work
 * board keeps its counts unshown and says why.
 */
export function CompanyOverviewPanel({ data }: { data: Overview }): ReactElement {
  const company = data.company;
  const charter = company.charter;
  const metrics = data.metrics;
  const work = data.work;
  const events = recentEvents(data);
  const [view, setView] = useState<OverviewView>("charter");
  const tabs = OVERVIEW_TABS.map((tab) => ({
    ...tab,
    count:
      tab.id === "organization"
        ? company.employments.length
        : tab.id === "objectives"
          ? company.objectives.length
          : tab.id === "events"
            ? events.length
            : null,
  }));
  const selectView = (id: string) => {
    const next = OVERVIEW_TABS.find((tab) => tab.id === id);
    if (next) setView(next.id);
  };

  return (
    <div className="space-y-3">
      {!data.invariants_ok ? (
        <div className="rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 px-3 py-2.5 text-xs">
          <p className="font-semibold text-agent-status-attention">
            This company has structural problems that need repair
          </p>
          <ul className="mt-1 list-disc space-y-0.5 pl-4 text-agent-ink-secondary">
            {data.invariant_problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </div>
      ) : null}

      <CompanyTabs label="Overview views" tabs={tabs} value={view} onChange={selectView} />

      <CompanyTabPanel label="Charter" active={view === "charter"}>
        <CompanyCard
          title="Charter"
          hint="The mission, vision and values this company operates by."
        >
          <div className="space-y-2">
            <div>
              <p className="text-xs font-semibold text-agent-ink-secondary">Mission</p>
              <p className="text-xs text-agent-ink-primary">
                {charter.mission || "No mission has been recorded."}
              </p>
            </div>
            {charter.vision ? (
              <div>
                <p className="text-xs font-semibold text-agent-ink-secondary">Vision</p>
                <p className="text-xs text-agent-ink-secondary">{charter.vision}</p>
              </div>
            ) : null}
            {charter.values.length > 0 ? (
              <div className="flex flex-wrap gap-1.5 pt-1">
                {charter.values.map((value) => (
                  <Chip key={value}>{value}</Chip>
                ))}
              </div>
            ) : null}
          </div>
          <details className="rounded-xl border border-agent-line-subtle px-3 py-2">
            <summary className="cursor-pointer text-xs font-semibold text-agent-ink-secondary">
              Charter record
            </summary>
            <dl className="mt-2">
              <FactRow label="State">{company.state || "not reported"}</FactRow>
              <FactRow label="Archetype">{company.archetype || "not reported"}</FactRow>
              <FactRow label="Autonomy tier">{charter.autonomy_tier || "not reported"}</FactRow>
              <FactRow label="Daily budget">
                {charter.budget_daily_usd === null
                  ? "not set"
                  : `${charter.budget_daily_usd} ${charter.currency}`}
              </FactRow>
              <FactRow label="Total budget">
                {charter.budget_total_usd === null
                  ? "not set"
                  : `${charter.budget_total_usd} ${charter.currency}`}
              </FactRow>
              <FactRow label="Constraints">
                {charter.constraints.length > 0 ? charter.constraints.join("; ") : "none recorded"}
              </FactRow>
              <FactRow label="Created">
                {company.created_at > 0
                  ? new Date(company.created_at * 1000).toLocaleString()
                  : "not reported"}
              </FactRow>
              <FactRow label="Updated">
                {company.updated_at > 0
                  ? new Date(company.updated_at * 1000).toLocaleString()
                  : "not reported"}
              </FactRow>
            </dl>
          </details>
        </CompanyCard>
      </CompanyTabPanel>

      <CompanyTabPanel label="Organization" active={view === "organization"}>
        <CompanyCard
          title="Organization"
          hint="The reporting line from the overview's employments and units."
        >
          <CompanyOrgChart data={data} />
        </CompanyCard>
      </CompanyTabPanel>

      <CompanyTabPanel label="Metrics" active={view === "metrics"}>
        <CompanyCard
          title="Headline metrics"
          hint="Read from the overview. A figure the server did not send stays not reported."
        >
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
            <Tile label="Health" value={healthLabel(data.health)} />
            <Tile label="Employees" value={<MeasuredCount value={metrics.headcount ?? null} />} />
            <Tile
              label="Active"
              value={<MeasuredCount value={metrics.active_headcount ?? null} />}
            />
            <Tile
              label="Projects"
              value={<MeasuredCount value={metrics.project_count ?? null} />}
            />
            <Tile
              label="Open work"
              value={<MeasuredCount value={work.reachable ? (work.open_items ?? null) : null} />}
            />
            <Tile
              label="Blocked"
              value={<MeasuredCount value={work.reachable ? (work.blocked_items ?? null) : null} />}
            />
            <Tile label="Rooms" value={<MeasuredCount value={metrics.room_count ?? null} />} />
            <Tile
              label="Pending approvals"
              value={<MeasuredCount value={metrics.pending_approvals ?? null} />}
            />
          </div>
          {!work.reachable ? (
            <p className="text-xs text-agent-status-attention">
              The work board could not be read, so its counts are not reported:{" "}
              {work.error ?? "the Gateway gave no reason"}.
            </p>
          ) : null}
        </CompanyCard>
      </CompanyTabPanel>

      <CompanyTabPanel label="Objectives" active={view === "objectives"}>
        <CompanyCard
          title="Objectives"
          hint="Key results state the basis they were measured on; an unmeasured result is not 0."
        >
          {company.objectives.length === 0 ? (
            <p className="text-xs text-agent-ink-tertiary">No objectives have been recorded.</p>
          ) : (
            <div className="space-y-2">
              {company.objectives.map((objective) => (
                <div
                  key={objective.objective_id}
                  className="rounded-xl border border-agent-line-subtle p-3"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-xs font-semibold text-agent-ink-primary">
                      {objective.title}
                    </span>
                    <Chip tone={objectiveTone(objective.status)}>{objective.status}</Chip>
                  </div>
                  {objective.key_results.length > 0 ? (
                    <dl className="mt-1">
                      {objective.key_results.map((result) => (
                        <FactRow key={result.key_result_id} label={result.title}>
                          {result.current === null
                            ? `target ${result.target ?? "?"}${result.unit} (not measured)`
                            : `${result.current}${result.unit} of ${result.target ?? "?"}${result.unit} (${result.current_basis})`}
                        </FactRow>
                      ))}
                    </dl>
                  ) : null}
                </div>
              ))}
            </div>
          )}
        </CompanyCard>
      </CompanyTabPanel>

      <CompanyTabPanel label="Recent events" active={view === "events"}>
        <CompanyCard
          title="Recent events"
          hint="Loop outcomes, rituals and approvals the overview already carries."
        >
          {events.length === 0 ? (
            <p className="text-xs text-agent-ink-tertiary">
              Nothing recent has been reported. The loop has not produced an outcome, run a ritual
              or asked for an approval yet.
            </p>
          ) : (
            <ol className="space-y-2">
              {events.map((event) => (
                <li key={event.id} className="flex gap-2">
                  <span
                    aria-hidden="true"
                    className="mt-1 inline-block size-1.5 shrink-0 rounded-full bg-agent-status-busy"
                  />
                  <div className="min-w-0">
                    <p className="text-xs text-agent-ink-primary">{event.label}</p>
                    <p className="text-xs text-agent-ink-tertiary">{formatTime(event.at)}</p>
                  </div>
                </li>
              ))}
            </ol>
          )}
        </CompanyCard>
      </CompanyTabPanel>
    </div>
  );
}
