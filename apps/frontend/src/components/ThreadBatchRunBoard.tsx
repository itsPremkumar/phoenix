"use client";

import React, { useCallback, useEffect, useRef, useState } from "react";
import { listBatches, type Batch } from "@/lib/batches";

const ACTIVE_BATCH_STATES = new Set(["queued", "running", "cancelling"]);

function isActiveBatch(batch: Batch): boolean {
  return ACTIVE_BATCH_STATES.has(batch.status.toLowerCase());
}

/** Shows durable batch progress for the selected thread; controls stay in Team Ops. */
export function ThreadBatchRunBoard(props: {
  threadId: string | null;
  onOpenTeamOps?: () => void;
}) {
  const [batches, setBatches] = useState<Batch[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const inFlight = useRef<string | null>(null);
  const threadIdRef = useRef(props.threadId);
  threadIdRef.current = props.threadId;
  const hasActiveRef = useRef(false);
  const hasErrorRef = useRef(false);

  const load = useCallback(async () => {
    const threadId = props.threadId;
    if (!threadId || inFlight.current === threadId) return;
    inFlight.current = threadId;
    try {
      const result = await listBatches(threadId);
      if (threadIdRef.current !== threadId) return;
      setBatches(result.slice(0, 3));
      hasActiveRef.current = result.some(isActiveBatch);
      hasErrorRef.current = false;
      setError(null);
    } catch (cause) {
      if (threadIdRef.current !== threadId) return;
      // Preserve previous rows and disclose the failed refresh instead of
      // presenting an unavailable read as an empty task list.
      hasErrorRef.current = true;
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (inFlight.current === threadId) inFlight.current = null;
      if (threadIdRef.current === threadId) setLoaded(true);
    }
  }, [props.threadId]);

  useEffect(() => {
    setBatches([]);
    setError(null);
    setLoaded(false);
    hasActiveRef.current = false;
    hasErrorRef.current = false;
    if (!props.threadId) return;
    void load();
    const timer = window.setInterval(() => {
      if (hasActiveRef.current || hasErrorRef.current) void load();
    }, 3_000);
    return () => {
      window.clearInterval(timer);
    };
  }, [props.threadId, load]);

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
            className="text-[10px] text-muted-foreground underline underline-offset-2 hover:text-foreground"
          >
            Team controls
          </button>
        )}
      </div>
      {error && (
        <p role="status" className="mt-1 text-[10px] text-amber-600">
          The batch list could not be refreshed ({error}); shown rows are the last read state.
        </p>
      )}
      {batches.map((batch) => (
        <div key={batch.id} className="mt-1 flex items-center gap-2 text-[10px]">
          <span className="min-w-0 flex-1 truncate" title={batch.title || batch.id}>
            {batch.title || batch.id}
          </span>
          <span
            className="rounded border border-border/70 px-1.5 py-0.5 font-mono"
            data-batch-status={batch.status}
          >
            {batch.status || "status unavailable"}
          </span>
        </div>
      ))}
    </section>
  );
}
