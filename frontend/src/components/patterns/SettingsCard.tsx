import * as React from "react";

export interface SettingsCardProps {
  title: string;
  description?: string;
  children: React.ReactNode;
  footer?: React.ReactNode;
}

export interface SettingsRowProps {
  label: string;
  description?: string;
  children: React.ReactNode;
}

/**
 * A titled settings section. Rows are separated by the card itself
 * (`divide-y`), so a `SettingsRow` stays a plain, reusable row instead of
 * owning its own border and doubling the rules when stacked.
 */
export function SettingsCard({
  title,
  description,
  children,
  footer,
}: SettingsCardProps): React.ReactElement {
  const titleId = React.useId();
  return (
    <section
      data-slot="settings-card"
      aria-labelledby={titleId}
      className="overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel"
    >
      <header className="border-b border-agent-line-subtle px-4 py-3">
        <h2 id={titleId} className="text-sm font-semibold text-agent-ink-primary">
          {title}
        </h2>
        {description ? (
          <p className="mt-1 text-xs text-agent-ink-secondary">{description}</p>
        ) : null}
      </header>
      <div className="divide-y divide-agent-line-subtle px-4">{children}</div>
      {footer ? (
        <footer className="border-t border-agent-line-subtle px-4 py-3">{footer}</footer>
      ) : null}
    </section>
  );
}

/**
 * One labelled setting. The label and its control are separate elements, so
 * the control keeps its own accessible name; wrapping a whole row in a
 * `<label>` would rename the control with the description too.
 */
export function SettingsRow({
  label,
  description,
  children,
}: SettingsRowProps): React.ReactElement {
  return (
    <div
      data-slot="settings-row"
      className="flex flex-wrap items-start justify-between gap-3 py-3"
    >
      <div className="min-w-0">
        <div className="text-sm font-medium text-agent-ink-primary">{label}</div>
        {description ? (
          <p className="mt-0.5 text-xs text-agent-ink-secondary">{description}</p>
        ) : null}
      </div>
      <div data-slot="settings-row-control" className="shrink-0">
        {children}
      </div>
    </div>
  );
}
