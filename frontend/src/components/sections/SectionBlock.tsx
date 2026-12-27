"use client";

import React from "react";

/**
 * A titled card for one independent block inside a tab.
 *
 * `SettingsCard` is for settings-shaped content; a read or a result needs a
 * header that can carry badges and actions beside its title, which is why this
 * stays local to the page.
 */
export function SectionBlock(props: {
  title: string;
  description?: string;
  aside?: React.ReactNode;
  children: React.ReactNode;
}) {
  const titleId = React.useId();
  return (
    <section
      aria-labelledby={titleId}
      className="overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel"
    >
      <header className="flex flex-wrap items-start justify-between gap-2 border-b border-agent-line-subtle px-4 py-3">
        <div className="min-w-0">
          <h2
            id={titleId}
            className="text-sm font-semibold text-agent-ink-primary"
          >
            {props.title}
          </h2>
          {props.description ? (
            <p className="mt-1 text-xs text-agent-ink-secondary">
              {props.description}
            </p>
          ) : null}
        </div>
        {props.aside ? (
          <div className="flex flex-wrap items-center gap-2">{props.aside}</div>
        ) : null}
      </header>
      <div className="space-y-3 px-4 py-3">{props.children}</div>
    </section>
  );
}
