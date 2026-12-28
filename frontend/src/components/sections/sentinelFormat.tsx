import { useId, useState } from "react";
import { useNoticeTimer } from "@/lib/use-notice";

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
