import type * as React from "react";
import { Button } from "../primitives/Button";

export interface StateBoundaryProps {
  loading?: boolean;
  error?: string | null;
  empty?: boolean;
  emptyState?: React.ReactNode;
  skeleton?: React.ReactNode;
  onRetry?: () => void;
  children: React.ReactNode;
}

/**
 * One read, four honest states, checked in the only safe order: error,
 * loading, empty, then the content.
 *
 * The error check comes first on purpose. A failed read returns no rows, so a
 * boundary that asked "is it empty" first would render "Nothing here yet" over
 * a broken connection - the failure would look like a fact about the data.
 * The error state names the failure and offers Retry when the caller can.
 */
export function StateBoundary({
  loading = false,
  error,
  empty = false,
  emptyState,
  skeleton,
  onRetry,
  children,
}: StateBoundaryProps): React.ReactElement {
  if (error !== null && error !== undefined) {
    return (
      <div
        data-slot="state-boundary"
        data-state="error"
        role="alert"
        className="flex flex-wrap items-center gap-3 rounded-xl border border-agent-line-subtle bg-agent-surface-panel px-4 py-3 text-sm text-agent-status-error"
      >
        <span className="min-w-0 flex-1">{error}</span>
        {onRetry ? (
          <Button variant="secondary" size="sm" onClick={onRetry}>
            Retry
          </Button>
        ) : null}
      </div>
    );
  }

  if (loading) {
    return (
      <div
        data-slot="state-boundary"
        data-state="loading"
        aria-busy="true"
        className="flex flex-col gap-2 rounded-xl border border-agent-line-subtle bg-agent-surface-panel px-4 py-3"
      >
        {skeleton ?? (
          <span className="block h-4 w-full max-w-60 animate-pulse rounded bg-agent-surface-raised" />
        )}
      </div>
    );
  }

  if (empty) {
    return (
      <div
        data-slot="state-boundary"
        data-state="empty"
        className="rounded-xl border border-agent-line-subtle bg-agent-surface-panel px-4 py-3 text-sm text-agent-ink-secondary"
      >
        {emptyState ?? null}
      </div>
    );
  }

  return (
    <div data-slot="state-boundary" data-state="ready">
      {children}
    </div>
  );
}
