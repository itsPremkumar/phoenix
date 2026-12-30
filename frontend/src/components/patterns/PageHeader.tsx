import type * as React from "react";

export interface PageHeaderProps {
  title: string;
  description?: string;
  eyebrow?: string;
  badge?: React.ReactNode;
  actions?: React.ReactNode;
  leading?: React.ReactNode;
  tabs?: React.ReactNode;
}

/**
 * The title block a page opens with.
 *
 * Deliberately a plain `div` and not a `header`: a `header` that is not nested
 * in sectioning content maps to the banner landmark, and a page header inside
 * an app shell is not the page's banner - the shell already owns that. One
 * `h1` per page is the rule, so `title` is required and is the only heading
 * this pattern emits; `tabs` sits below the title block because a tab strip
 * describes the page, not the title.
 */
export function PageHeader({
  title,
  description,
  eyebrow,
  badge,
  actions,
  leading,
  tabs,
}: PageHeaderProps): React.ReactElement {
  return (
    <div data-slot="page-header" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 items-start gap-3">
          {leading ? (
            <div data-slot="page-header-leading" className="shrink-0">
              {leading}
            </div>
          ) : null}
          <div className="min-w-0">
            {eyebrow ? (
              <p
                data-slot="page-header-eyebrow"
                className="text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary"
              >
                {eyebrow}
              </p>
            ) : null}
            <div className="flex flex-wrap items-center gap-2">
              <h1
                data-slot="page-header-title"
                className="text-xl font-semibold text-agent-ink-primary"
              >
                {title}
              </h1>
              {badge ? (
                <span data-slot="page-header-badge" className="inline-flex shrink-0">
                  {badge}
                </span>
              ) : null}
            </div>
            {description ? (
              <p
                data-slot="page-header-description"
                className="mt-1 max-w-3xl text-sm text-agent-ink-secondary"
              >
                {description}
              </p>
            ) : null}
          </div>
        </div>
        {actions ? (
          <div
            data-slot="page-header-actions"
            className="flex shrink-0 flex-wrap items-center gap-2"
          >
            {actions}
          </div>
        ) : null}
      </div>
      {tabs ? <div data-slot="page-header-tabs">{tabs}</div> : null}
    </div>
  );
}
