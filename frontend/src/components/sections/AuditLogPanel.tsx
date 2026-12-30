"use client";

import { RefreshCw, ScrollText } from "lucide-react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { Badge, Btn, EmptyState, ErrorBox, inputCls, SkeletonList } from "@/components/ui";
import {
  AUDIT_KINDS,
  type AuditEvent,
  type AuditPage,
  auditKindLabel,
  auditOutcomeTone,
  fetchAuditEvents,
} from "@/lib/audit";
import { errMsg } from "@/lib/http";

/** Rows requested per page; the server clamps to 1000. */
const PAGE_SIZE = 100;

/**
 * The audit trail, rendered in the System view.
 *
 * `GET /api/audit` has returned the append-only trail all along, but no client
 * function existed, so 185 stored events were invisible in the product. This
 * panel lists them newest-first, filters by kind, pages with the server cursor,
 * and expands a row's redacted detail instead of dumping raw JSON everywhere.
 */
export function AuditLogPanel() {
  const [kind, setKind] = useState("");
  const [page, setPage] = useState<AuditPage | null>(null);
  const [events, setEvents] = useState<AuditEvent[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);

  const load = useCallback(
    async (after?: number) => {
      setBusy(true);
      setError(null);
      try {
        const next = await fetchAuditEvents({
          limit: PAGE_SIZE,
          ...(after !== undefined ? { after } : {}),
          ...(kind ? { kind } : {}),
          // First page: newest rows. Later pages: the cursor window, so the
          // list does not shift under the reader between pages.
          recent: after === undefined,
        });
        setPage(next);
        setEvents((previous) =>
          after === undefined ? next.events : [...previous, ...next.events],
        );
      } catch (e) {
        setError(errMsg(e));
      } finally {
        setBusy(false);
      }
    },
    [kind],
  );

  useInitialLoad(load);

  const hasMore = page !== null && page.cursor > 0 && page.cursor < page.latest;

  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4 space-y-3">
      <div className="flex items-start justify-between gap-2 flex-wrap">
        <div>
          <h4 className="text-sm font-semibold flex items-center gap-1.5">
            <ScrollText className="size-4 text-primary" /> Audit trail
          </h4>
          <p className="text-[11px] text-muted-foreground mt-0.5">
            {error
              ? "The audit trail could not be read."
              : page
                ? `${events.length} of ${page.latest} recorded events${hasMore ? " (older pages available)" : ""}`
                : "Reading the recorded events…"}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <select
            className={inputCls}
            value={kind}
            onChange={(event) => setKind(event.target.value)}
            aria-label="Filter audit events by kind"
          >
            <option value="">All kinds</option>
            {AUDIT_KINDS.map((value) => (
              <option key={value} value={value}>
                {auditKindLabel(value)}
              </option>
            ))}
          </select>
          <Btn variant="ghost" onClick={() => void load()} disabled={busy}>
            <RefreshCw className={`size-3.5 ${busy ? "animate-spin" : ""}`} /> Refresh
          </Btn>
        </div>
      </div>

      {error && <ErrorBox message={error} onRetry={() => void load()} />}

      {!error && busy && events.length === 0 && <SkeletonList rows={4} />}

      {!error && !busy && events.length === 0 && (
        <EmptyState
          title="No audit events"
          hint="Nothing has been recorded for this filter yet. Events are written as agents run, tools execute and messages flow."
        />
      )}

      {events.length > 0 && (
        <ul className="divide-y divide-border/60">
          {events.map((event) => {
            const open = expanded === event.id;
            return (
              <li key={`${event.seq}-${event.id}`} className="cv-auto-row py-2">
                <button
                  type="button"
                  className="w-full text-left flex items-start gap-2 flex-wrap"
                  onClick={() => setExpanded(open ? null : event.id)}
                  aria-expanded={open}
                >
                  <span
                    className="font-mono text-[11px] text-muted-foreground shrink-0 w-40 truncate"
                    title={event.at}
                  >
                    {event.at}
                  </span>
                  <Badge tone="blue">{auditKindLabel(event.kind)}</Badge>
                  <Badge tone={auditOutcomeTone(event.outcome)}>{event.outcome}</Badge>
                  <span className="text-xs font-medium flex-1 min-w-0 truncate">
                    {event.action || "(no action)"}
                  </span>
                  <span className="text-[11px] text-muted-foreground">
                    {event.actor || "unknown actor"}
                  </span>
                </button>
                {event.summary && (
                  <p className="text-[11px] text-muted-foreground mt-1">{event.summary}</p>
                )}
                {open && (
                  <dl className="mt-2 grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 text-[11px]">
                    <Row label="Actor id" value={event.actorId} />
                    <Row label="Agent" value={event.agentId} />
                    <Row label="Session" value={event.sessionId} />
                    <Row label="Run" value={event.runId} />
                    <Row label="Tool" value={event.toolName} />
                    <Row label="Tool call" value={event.toolCallId} />
                    <Row label="Source" value={`${event.sourceId} #${event.sourceSequence}`} />
                    <Row label="Sequence" value={String(event.seq)} />
                    {event.detail && (
                      <div className="sm:col-span-2">
                        <dt className="text-muted-foreground">Detail (redacted by the server)</dt>
                        <dd>
                          <pre className="mt-1 max-h-60 overflow-auto rounded-lg bg-muted/40 p-2 text-[11px] whitespace-pre-wrap break-all">
                            {event.detail}
                          </pre>
                        </dd>
                      </div>
                    )}
                  </dl>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {hasMore && (
        <div className="flex justify-center">
          <Btn variant="ghost" onClick={() => void load(page.cursor)} disabled={busy}>
            {busy ? "Loading…" : "Load older events"}
          </Btn>
        </div>
      )}
    </div>
  );
}

function Row(props: { label: string; value: string | null }) {
  if (!props.value) return null;
  return (
    <div className="flex gap-1 min-w-0">
      <dt className="text-muted-foreground shrink-0">{props.label}:</dt>
      <dd className="truncate" title={props.value}>
        {props.value}
      </dd>
    </div>
  );
}
