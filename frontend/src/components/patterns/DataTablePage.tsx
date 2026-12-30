import type * as React from "react";
import { cn } from "@/lib/utils";
import { Button } from "../primitives/Button";

export interface DataColumn<T> {
  id: string;
  header: string;
  cell: (row: T) => React.ReactNode;
  className?: string;
}

export interface DataTablePageProps<T> {
  caption: string;
  columns: DataColumn<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  empty: React.ReactNode;
  loading?: boolean;
  error?: string | null;
  onRetry?: () => void;
}

/** Placeholder rows: enough to read as "table, loading", not as content. */
const SKELETON_ROWS = 3;

/**
 * A table-shaped page section.
 *
 * The body is one ordered decision: error, then loading, then empty, then
 * rows. A failed read must never fall through to the empty node - "no rows"
 * and "the read failed" are different facts - so the error row is checked
 * first and carries a Retry action when the caller can retry. The caption and
 * column headers stay rendered in every state, which is what keeps an error
 * from looking like an empty table.
 */
export function DataTablePage<T>({
  caption,
  columns,
  rows,
  rowKey,
  empty,
  loading = false,
  error,
  onRetry,
}: DataTablePageProps<T>): React.ReactElement {
  const hasError = error !== null && error !== undefined;

  return (
    <div
      data-slot="data-table-page"
      className="overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel"
    >
      <div className="overflow-x-auto">
        <table
          className="w-full border-collapse text-left text-sm"
          aria-busy={loading || undefined}
        >
          <caption
            data-slot="data-table-caption"
            className="border-b border-agent-line-subtle px-4 py-3 text-left text-sm font-semibold text-agent-ink-primary"
          >
            {caption}
          </caption>
          <thead>
            <tr className="border-b border-agent-line-subtle">
              {columns.map((column) => (
                <th
                  key={column.id}
                  scope="col"
                  className={cn(
                    "px-4 py-2 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary",
                    column.className,
                  )}
                >
                  {column.header}
                </th>
              ))}
            </tr>
          </thead>
          <tbody data-slot="data-table-body">
            {hasError ? (
              <tr data-slot="data-table-error">
                <td colSpan={columns.length} className="px-4 py-6">
                  <div
                    role="alert"
                    className="flex flex-wrap items-center gap-3 text-sm text-agent-status-error"
                  >
                    <span className="min-w-0 flex-1">{error}</span>
                    {onRetry ? (
                      <Button variant="secondary" size="sm" onClick={onRetry}>
                        Retry
                      </Button>
                    ) : null}
                  </div>
                </td>
              </tr>
            ) : loading ? (
              Array.from({ length: SKELETON_ROWS }, (_, row) => row).map((row) => (
                <tr
                  key={`skeleton-${row}`}
                  data-slot="data-table-skeleton"
                  className="border-b border-agent-line-subtle last:border-0"
                >
                  {columns.map((column) => (
                    <td key={column.id} aria-hidden="true" className="px-4 py-3">
                      <span className="block h-3 w-full max-w-40 animate-pulse rounded bg-agent-surface-raised" />
                    </td>
                  ))}
                </tr>
              ))
            ) : rows.length === 0 ? (
              <tr>
                <td
                  data-slot="data-table-empty"
                  colSpan={columns.length}
                  className="px-4 py-6 text-sm text-agent-ink-secondary"
                >
                  {empty}
                </td>
              </tr>
            ) : (
              rows.map((row) => (
                <tr
                  key={rowKey(row)}
                  className="border-b border-agent-line-subtle last:border-0 hover:bg-agent-surface-raised"
                >
                  {columns.map((column) => (
                    <td
                      key={column.id}
                      className={cn("px-4 py-3 text-agent-ink-primary", column.className)}
                    >
                      {column.cell(row)}
                    </td>
                  ))}
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
