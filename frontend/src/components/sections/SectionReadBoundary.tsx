import type React from "react";
import { StateBoundary } from "@/components/patterns";
import { SkeletonList } from "@/components/ui";

/** Shared read-state boundary for section panels: loading/error/empty/data. */
export function SectionReadBoundary(props: {
  loading: boolean;
  hasData: boolean;
  error: string | null;
  empty?: boolean | undefined;
  emptyState?: React.ReactNode;
  skeletonRows?: number | undefined;
  onRetry: () => void;
  children: React.ReactNode;
}) {
  return (
    <StateBoundary
      loading={props.loading && !props.hasData}
      error={!props.hasData ? props.error : null}
      empty={!props.loading && props.error === null && (props.empty ?? false)}
      emptyState={props.emptyState}
      onRetry={props.onRetry}
      skeleton={<SkeletonList rows={props.skeletonRows ?? 3} />}
    >
      {props.children}
    </StateBoundary>
  );
}
