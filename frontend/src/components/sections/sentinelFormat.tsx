import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { RefreshCw } from "lucide-react";
import { useNoticeTimer } from "@/lib/use-notice";
import { Badge, Btn, ErrorBox, Notice, SkeletonList } from "@/components/ui";
import { PageHeader, PageTabs, SettingsCard, StateBoundary, pageTabIds } from "@/components/patterns";

export function formatByKind(byKind: Record<string, number>): string {
  return Object.entries(byKind)
    .map(([kind, count]) => `${kind} ${count}`)
    .join(", ");
}

export function formatCheckedYesNo(checked: Record<string, boolean>): string {
  return Object.entries(checked)
    .map(([name, ok]) => `${name} ${ok ? "yes" : "no"}`)
    .join(" · ");
}

export function PassHistoryTableHead() {
  return (
    <thead className="text-agent-ink-tertiary">
      <tr>
        <th scope="col" className="py-1 pr-3">Recorded</th>
        <th scope="col" className="py-1 pr-3">State</th>
        <th scope="col" className="py-1 pr-3">Finished</th>
        <th scope="col" className="py-1 pr-3">Signals</th>
        <th scope="col" className="py-1 pr-3">Escalations</th>
        <th scope="col" className="py-1 pr-3">By kind</th>
        <th scope="col" className="py-1 pr-3">Checked</th>
      </tr>
    </thead>
  );
}

/** Pass state badge used by Sentinel/Supervisor history rows. */
export function PassStateBadge({ state }: { state: string | null | undefined }) {
  return (
    <Badge tone={state === "completed" ? "green" : "gray"}>
      {state ?? "not reported"}
    </Badge>
  );
}

/** Shared tab/refresh/notice shell state for Sentinel-style section pages. */
export function useSectionTabs<T extends string>(tabIds: readonly T[], initial: T, noticeMs: number) {
  const [tab, setTab] = useState<T>(initial);
  const [refreshKey, setRefreshKey] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const tabsBaseId = useId();
  const { flash } = useNoticeTimer(setNotice, noticeMs);
  const selectTab = (id: string) => {
    const next = tabIds.find((candidate) => candidate === id);
    if (next) setTab(next);
  };
  const bumpRefresh = () => setRefreshKey((key) => key + 1);
  return { tab, refreshKey, notice, flash, tabsBaseId, selectTab, bumpRefresh };
}

/** Shared page shell for Sentinel/Supervisor sections (header + tabs + notice slot). */
export function SectionShell<T extends string>(props: {
  title: string;
  description: string;
  tabsBaseId: string;
  ariaLabel: string;
  tabIds: readonly T[];
  tabLabels: Record<T, string>;
  tab: T;
  onTabChange: (id: string) => void;
  onRefresh: () => void;
  notice: string | null;
  children: ReactNode;
}) {
  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title={props.title}
          description={props.description}
          actions={
            <Btn variant="ghost" onClick={props.onRefresh}>
              <RefreshCw className="size-3.5" /> Refresh
            </Btn>
          }
          tabs={
            <PageTabs
              id={props.tabsBaseId}
              aria-label={props.ariaLabel}
              items={props.tabIds.map((id) => ({ id, label: props.tabLabels[id] }))}
              value={props.tab}
              onChange={props.onTabChange}
              getPanelId={(tabId) => pageTabIds(props.tabsBaseId, tabId).panel}
            />
          }
        />

        {props.notice && <Notice message={props.notice} />}

        {props.children}
      </div>
    </div>
  );
}

/**
 * Auto-loading resource hook used by Sentinel/Supervisor panels.
 * Loads once on mount (stable load callback) and exposes manual reload.
 * Behavior-preserving extraction of the repeated load/error/loading pattern.
 */
export function useAsyncResource<T>(
  loader: () => Promise<T>,
  formatError: (e: unknown) => string,
) {
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const loaderRef = useRef(loader);
  const formatRef = useRef(formatError);
  loaderRef.current = loader;
  formatRef.current = formatError;
  const load = useCallback(async () => {
    setLoading(true);
    try {
      setValue(await loaderRef.current());
      setError(null);
    } catch (e) {
      setError(formatRef.current(e));
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    void (async () => {
      await load();
    })();
  }, [load]);
  return { value, setValue, error, setError, loading, load };
}

/**
 * Manual-load variant (no auto-load on mount) for "Read ..." panels.
 * Same load/error/loading semantics as useAsyncResource.
 */
export function useManualAsyncResource<T>(
  loader: () => Promise<T>,
  formatError: (e: unknown) => string,
) {
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const loaderRef = useRef(loader);
  const formatRef = useRef(formatError);
  loaderRef.current = loader;
  formatRef.current = formatError;
  const load = useCallback(async () => {
    setLoading(true);
    try {
      setValue(await loaderRef.current());
      setError(null);
    } catch (e) {
      setError(formatRef.current(e));
    } finally {
      setLoading(false);
    }
  }, []);
  return { value, error, loading, load };
}

/**
 * Shared SettingsCard + StateBoundary shell for Sentinel/Supervisor ledger panels.
 * Preserves existing loading/error/refresh rendering; callers supply exact conditions.
 */
export function LedgerPanel<T>(props: {
  title: string;
  description: string;
  value: T | null;
  error: string | null;
  loading: boolean;
  onRetry: () => void;
  unavailableMessage: (error: string) => string;
  refreshErrorMessage: (error: string) => string;
  skeletonRows?: number;
  contentClassName?: string;
  children: (value: T) => ReactNode;
}) {
  const skeletonRows = props.skeletonRows ?? 2;
  const contentClassName = props.contentClassName ?? "space-y-2";
  return (
    <SettingsCard title={props.title} description={props.description}>
      <div className={`${contentClassName} py-3`}>
        <StateBoundary
          loading={props.loading}
          skeleton={<SkeletonList rows={skeletonRows} />}
          error={!props.value && props.error ? props.unavailableMessage(props.error) : null}
          onRetry={props.onRetry}
        >
          {props.value ? (
            <div className={contentClassName}>
              {props.error && <ErrorBox message={props.refreshErrorMessage(props.error)} onRetry={props.onRetry} />}
              {props.children(props.value)}
            </div>
          ) : null}
        </StateBoundary>
      </div>
    </SettingsCard>
  );
}
