import type * as React from "react";
import { formatCount } from "./project-presentation";

/** The four measured facts the strip may state, each `null` when unread. */
export interface ProjectSummary {
  projects: number | null;
  crew: number | null;
  solo: number | null;
  /** Projects whose roster read did not answer; a count is not complete over them. */
  unknownCrew: number;
  boardTasks: number | null;
  /** The project list itself did not answer, so no per-project count is known. */
  unread: boolean;
}

interface SummaryTile {
  key: string;
  label: string;
  value: number | null;
  hint: string;
}

/**
 * The strip above the list: four numbers, each with its basis.
 *
 * A tile whose read did not answer says "not reported" in words. It never
 * renders `0`, because zero is a measurement ("there are none") and an
 * unanswered read is not one. Board tasks is `null` here on purpose: the
 * project list route does not report board counts, so the strip says so
 * instead of counting something it never read.
 */
export function ProjectSummaryStrip(props: {
  summary: ProjectSummary;
  loading: boolean;
}): React.ReactElement {
  const unresolved =
    props.summary.unknownCrew > 0 ? `${props.summary.unknownCrew} not reported` : "";
  const unread = "the project list could not be read";
  const tiles: SummaryTile[] = [
    {
      key: "projects",
      label: "Projects",
      value: props.summary.projects,
      hint: props.summary.unread ? unread : "on this installation",
    },
    {
      key: "crew",
      label: "Team crews",
      value: props.summary.crew,
      hint: props.summary.unread ? unread : unresolved || "two or more agents",
    },
    {
      key: "solo",
      label: "Solo crews",
      value: props.summary.solo,
      hint: props.summary.unread ? unread : unresolved || "exactly one agent",
    },
    {
      key: "board",
      label: "Board tasks",
      value: props.summary.boardTasks,
      hint: "not carried by the project list read",
    },
  ];
  return (
    <dl
      data-slot="project-summary"
      aria-label="Project summary"
      className="grid grid-cols-2 gap-2 lg:grid-cols-4"
    >
      {tiles.map((tile) => (
        <div
          key={tile.key}
          data-summary-key={tile.key}
          className="rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2.5"
        >
          <dt className="text-xs font-medium text-agent-ink-secondary">{tile.label}</dt>
          <dd
            className={`mt-0.5 text-lg font-semibold leading-tight ${
              tile.value === null ? "text-agent-status-attention" : "text-agent-ink-primary"
            }`}
          >
            {props.loading ? (
              <span
                aria-hidden="true"
                className="inline-block h-5 w-10 animate-pulse rounded bg-agent-surface-raised"
              />
            ) : (
              formatCount(tile.value)
            )}
          </dd>
          <dd className="text-xs text-agent-ink-tertiary">{tile.hint}</dd>
        </div>
      ))}
    </dl>
  );
}
