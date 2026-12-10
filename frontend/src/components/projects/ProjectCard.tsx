import * as React from "react";

/**
 * One titled block in the project hub.
 *
 * A card owns exactly one read (or one facet), so its heading names the read
 * and the body is free to carry its own loading, failure and empty states
 * without blanking the page around it.
 */
export function ProjectCard(props: {
  title: string;
  icon?: React.ReactNode;
  actions?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}): React.ReactElement {
  const headingId = React.useId();
  return (
    <section
      aria-labelledby={headingId}
      data-slot="project-card"
      className={`space-y-3 rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4 ${props.className ?? ""}`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2
          id={headingId}
          className="inline-flex items-center gap-1.5 text-sm font-semibold text-agent-ink-primary"
        >
          {props.icon}
          {props.title}
        </h2>
        {props.actions ? <div className="flex items-center gap-1.5">{props.actions}</div> : null}
      </div>
      {props.children}
    </section>
  );
}
