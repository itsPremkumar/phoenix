"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { type Batch, type BatchItem, batchItems, listBatches } from "@/lib/batches";
import { followVisibility } from "@/lib/visibility";

const ACTIVE_BATCH_STATES = new Set(["queued", "running", "cancelling"]);

/**
 * How many batches the inline board renders. The list is capped to keep the
 * chat transcript readable, and the cap is disclosed with the real total so a
 * truncated list never reads as the whole one.
 */
const MAX_BOARD_BATCHES = 3;

function isActiveBatch(batch: Batch): boolean {
  return ACTIVE_BATCH_STATES.has(batch.status.toLowerCase());
}

/** Shows durable batch progress for the selected thread; controls stay in Team Ops. */
export function ThreadBatchRunBoard(props: {
  threadId: string | null;
  onOpenTeamOps?: () => void;
}) {
  const [batches, setBatches] = useState<Batch[]>([]);
  /** The server's batch count for the last successful read; the board shows a slice of it. */
  const [batchTotal, setBatchTotal] = useState<number | null>(null);
  const [expandedBatchId, setExpandedBatchId] = useState<string | null>(null);
  const [itemsByBatch, setItemsByBatch] = useState<Record<string, BatchItem[]>>({});
  const [itemErrors, setItemErrors] = useState<Record<string, string | null>>({});
  const [loadingItemBatch, setLoadingItemBatch] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  /**
   * Whether the 3s sweep has anything to do: an active batch or a failed read
   * to retry. Terminated, cleanly read lists stop the interval entirely.
   */
  const [sweep, setSweep] = useState(false);
  const inFlight = useRef<string | null>(null);
  const threadIdRef = useRef(props.threadId);
  const expandedBatchRef = useRef<string | null>(expandedBatchId);
  // Latest-value refs read by async reads; synced after commit, never during render.
  useEffect(() => {
    threadIdRef.current = props.threadId;
  }, [props.threadId]);
  useEffect(() => {
    expandedBatchRef.current = expandedBatchId;
  }, [expandedBatchId]);
  const itemReads = useRef(new Set<string>());
  const hasActiveRef = useRef(false);
  const hasErrorRef = useRef(false);

  const readBatchItems = useCallback(async (threadId: string, batchId: string) => {
    const requestKey = `${threadId}\0${batchId}`;
    if (itemReads.current.has(requestKey)) return;
    itemReads.current.add(requestKey);
    setLoadingItemBatch(batchId);
    try {
      const items = await batchItems(threadId, batchId);
      if (threadIdRef.current !== threadId || expandedBatchRef.current !== batchId) return;
      setItemsByBatch((previous) => ({ ...previous, [batchId]: items }));
      setItemErrors((previous) => ({ ...previous, [batchId]: null }));
    } catch (cause) {
      if (threadIdRef.current !== threadId || expandedBatchRef.current !== batchId) return;
      setItemErrors((previous) => ({
        ...previous,
        [batchId]: cause instanceof Error ? cause.message : String(cause),
      }));
    } finally {
      itemReads.current.delete(requestKey);
      if (threadIdRef.current === threadId && expandedBatchRef.current === batchId) {
        setLoadingItemBatch(null);
      }
    }
  }, []);

  const landBatches = useCallback(
    (threadId: string, result: Batch[]) => {
      if (threadIdRef.current !== threadId) return;
      setBatches(result.slice(0, MAX_BOARD_BATCHES));
      setBatchTotal(result.length);
      const active = result.some(isActiveBatch);
      hasActiveRef.current = active;
      hasErrorRef.current = false;
      setSweep(active);
      setError(null);
      const expanded = expandedBatchRef.current;
      if (expanded && result.some((batch) => batch.id === expanded && isActiveBatch(batch))) {
        void readBatchItems(threadId, expanded);
      }
    },
    [readBatchItems],
  );

  const failBatches = useCallback((threadId: string, cause: unknown) => {
    if (threadIdRef.current !== threadId) return;
    // Preserve previous rows and disclose the failed refresh instead of
    // presenting an unavailable read as an empty task list.
    hasErrorRef.current = true;
    // A failed read keeps the sweep armed: the 3s retry is how it recovers.
    setSweep(true);
    setError(cause instanceof Error ? cause.message : String(cause));
  }, []);

  const load = useCallback(async () => {
    const threadId = props.threadId;
    if (!threadId || inFlight.current === threadId) return;
    inFlight.current = threadId;
    try {
      landBatches(threadId, await listBatches(threadId));
    } catch (cause) {
      failBatches(threadId, cause);
    } finally {
      if (inFlight.current === threadId) inFlight.current = null;
      if (threadIdRef.current === threadId) setLoaded(true);
    }
  }, [props.threadId, landBatches, failBatches]);

  const toggleBatch = (batchId: string) => {
    const threadId = props.threadId;
    if (!threadId) return;
    if (expandedBatchRef.current === batchId) {
      expandedBatchRef.current = null;
      setExpandedBatchId(null);
      return;
    }
    expandedBatchRef.current = batchId;
    setExpandedBatchId(batchId);
    void readBatchItems(threadId, batchId);
  };

  // A different thread supersedes the board: reset during render (React's
  // prop-change pattern) instead of in an effect.
  const [readThreadId, setReadThreadId] = useState(props.threadId);
  if (readThreadId !== props.threadId) {
    setReadThreadId(props.threadId);
    setBatches([]);
    setBatchTotal(null);
    setExpandedBatchId(null);
    setItemsByBatch({});
    setItemErrors({});
    setLoadingItemBatch(null);
    setError(null);
    setLoaded(false);
    setSweep(false);
  }

  useEffect(() => {
    hasActiveRef.current = false;
    hasErrorRef.current = false;
    const threadId = props.threadId;
    if (!threadId) return undefined;
    let live = true;
    listBatches(threadId).then(
      (result) => {
        if (!live) return;
        landBatches(threadId, result);
        setLoaded(true);
      },
      (cause: unknown) => {
        if (!live) return;
        failBatches(threadId, cause);
        setLoaded(true);
      },
    );
    return () => {
      live = false;
    };
  }, [props.threadId, landBatches, failBatches]);

  // The 3s sweep is armed only while there is something to refresh, and it
  // follows the window: a hidden board can show nothing, so the interval is
  // cleared there and one immediate retry runs when it is shown again.
  useEffect(() => {
    if (!props.threadId || !sweep) return undefined;
    return followVisibility(
      () =>
        window.setInterval(() => {
          if (hasActiveRef.current || hasErrorRef.current) void load();
        }, 3_000),
      () => {
        if (hasActiveRef.current || hasErrorRef.current) void load();
      },
    );
  }, [props.threadId, sweep, load]);

  if (!props.threadId || (!loaded && !error) || (loaded && batches.length === 0 && !error)) {
    return null;
  }

  return (
    <section
      className="mx-auto my-2 w-full max-w-4xl rounded-lg border border-border/60 bg-muted/20 px-3 py-2"
      aria-label="Delegated work status"
      data-thread-batch-run-board
    >
      <div className="flex items-center gap-2">
        <h3 className="flex-1 text-[11px] font-semibold">Delegated work</h3>
        {props.onOpenTeamOps && (
          <button
            type="button"
            onClick={props.onOpenTeamOps}
            className="text-[11px] text-muted-foreground underline underline-offset-2 hover:text-foreground"
          >
            Team controls
          </button>
        )}
      </div>
      {error && (
        <output className="mt-1 block text-[11px] text-amber-600">
          The batch list could not be refreshed ({error}); shown rows are the last read state.
        </output>
      )}
      {batchTotal !== null && batchTotal > batches.length && (
        <p className="mt-1 text-[11px] text-muted-foreground">
          Showing {batches.length} of {batchTotal} batches; the rest are in Team Ops.
        </p>
      )}
      {batches.map((batch) => {
        const batchItems = itemsByBatch[batch.id];
        return (
          <div
            key={batch.id}
            className="mt-1 rounded border border-border/50 px-2 py-1 text-[11px]"
          >
            <div className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate" title={batch.title || batch.id}>
                {batch.title || batch.id}
              </span>
              <span
                className="rounded border border-border/70 px-1.5 py-0.5 font-mono"
                data-batch-status={batch.status}
              >
                {batch.status || "status unavailable"}
              </span>
              <button
                type="button"
                aria-expanded={expandedBatchId === batch.id}
                onClick={() => toggleBatch(batch.id)}
                className="text-muted-foreground underline underline-offset-2 hover:text-foreground"
              >
                {expandedBatchId === batch.id ? "Hide details" : "Details"}
              </button>
            </div>
            {expandedBatchId === batch.id && (
              <div className="mt-1 border-t border-border/50 pt-1">
                {itemErrors[batch.id] ? (
                  <output className="block text-amber-600">
                    Task details could not be read ({itemErrors[batch.id]}).
                  </output>
                ) : !batchItems ? (
                  <p className="text-muted-foreground">
                    {loadingItemBatch === batch.id
                      ? "Loading task details…"
                      : "No task details loaded."}
                  </p>
                ) : batchItems.length === 0 ? (
                  <p className="text-muted-foreground">The server reported no task items.</p>
                ) : (
                  batchItems.map((item) => (
                    <div key={item.id} className="py-1">
                      <p className="font-medium">
                        {item.label || item.id} · {item.status || "status unavailable"}
                      </p>
                      {item.resultPreview && (
                        <p className="mt-0.5 whitespace-pre-wrap break-words text-muted-foreground">
                          {item.resultPreview}
                        </p>
                      )}
                      {item.error && (
                        <p className="mt-0.5 break-words text-destructive">{item.error}</p>
                      )}
                    </div>
                  ))
                )}
              </div>
            )}
          </div>
        );
      })}
    </section>
  );
}
