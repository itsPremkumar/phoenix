"use client";

import {
  AlertTriangle,
  ArrowDownToLine,
  CircleDot,
  Clock,
  Network,
  RefreshCw,
  Search,
  Wrench,
} from "lucide-react";
// External Alpha — read every cross-installation conversation.
//
// This is the transcript/forensics companion to the "Alpha Network" tab. Alpha
// Network owns pairing and delivery control; this tab owns *reading* what the
// cross-installation plane actually exchanged, including the local Agent turns
// those remote messages produced.
//
// The honesty rules this file implements, in order of importance:
//
//  1. Two sides, never merged. A `peer_message` entry and a `local_reply` entry
//     render differently and are labelled differently, because a merged stream
//     would let a reader believe a remote peer said something the local Agent
//     said.
//  2. Untrusted text is data. Peer text is rendered as escaped text by React's
//     normal rendering path. It is never injected as raw HTML, never executed,
//     and never promoted into a prompt. It came from another machine.
//  3. "Disabled" is not "no traffic". The plane defaults OFF; an off plane must
//     say so rather than showing an empty list.
//  4. Bounded is not complete. `truncated` and `events_truncated` are rendered
//     as warnings, not swallowed.
//  5. A failed request is never an empty list.
import type React from "react";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { PageHeader, PageTabs, SettingsCard, StateBoundary } from "@/components/patterns";
import { SectionTabPanel } from "@/components/sections/SectionTabPanel";
import { Badge, Btn, EmptyState, ErrorBox, inputCls, Notice, SkeletonList } from "@/components/ui";
import {
  exportTranscript,
  getTranscript,
  getTranscriptAnalytics,
  getTurnForensics,
  getTurnTrace,
  listPeerEvents,
  listTranscripts,
  type PeerEvent,
  searchTranscripts,
  type Transcript,
  type TranscriptAnalytics,
  type TranscriptEntry,
  type TranscriptIndexEntry,
  type TranscriptSearchResult,
  type TranscriptTurn,
  type TurnTrace,
  transcriptRoleLabel,
} from "@/lib/external-alpha";
import { errMsg } from "@/lib/http";
import {
  getPhoenixLinkIdentity,
  getPhoenixLinkIdentityFailure,
  subscribePhoenixLinkIdentityFailure,
} from "@/lib/phoenix-link";
import { clockTime, hasTime } from "@/lib/time";
import { OBJECT_URL_REVOKE_MS } from "@/lib/timings";
import { useAsyncRead } from "@/lib/use-async-read";
import { followVisibility, pollWhileVisible } from "@/lib/visibility";
import { PhoenixLinkPanel } from "./PhoenixLinkPanel";

type SubTab = "overview" | "conversations" | "search" | "timeline" | "forensics";

/**
 * Every domain this page owns, in the order the tab strip shows them. The
 * labels here are the tab labels *and* the panel labels (`tabLabel`), so the
 * tablist and its panels cannot drift apart.
 */
const SUB_TABS: Array<{ id: SubTab; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "conversations", label: "Conversations" },
  { id: "search", label: "Search" },
  { id: "timeline", label: "Live timeline" },
  { id: "forensics", label: "Forensics" },
];

function tabLabel(id: SubTab): string {
  return SUB_TABS.find((entry) => entry.id === id)?.label ?? id;
}

function tone(value: string | null): "green" | "amber" | "red" | "gray" | "blue" {
  if (value === "delivered" || value === "read" || value === "success" || value === "paired")
    return "green";
  if (value === "failed" || value === "error" || value === "blocked" || value === "interrupted")
    return "red";
  if (value === "queued" || value === "pending" || value === "running") return "amber";
  if (value === "delivering" || value === "peer_message") return "blue";
  return "gray";
}

function peerLabel(peerId: string | null): string {
  // No fabricated identity: a removed peer reads as unknown, not as blank space.
  return peerId ?? "Peer not reported";
}

/**
 * The conversation's own title, coerced.
 *
 * `transcript.conversation` is a raw record, so `title` is `unknown` — reading it
 * directly would render an object as a React child. Falls back to the id rather
 * than to an empty heading.
 */
function conversationTitle(transcript: Transcript, conversationId: string): string {
  const title = transcript.conversation["title"];
  return typeof title === "string" && title.trim() ? title : conversationId;
}

/** One labelled metric tile. The optional child is the honesty note. */
function Metric({
  label,
  value,
  children,
}: {
  label: string;
  value: React.ReactNode;
  children?: React.ReactNode;
}) {
  return (
    <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
      <div className="text-xs uppercase tracking-wide text-muted-foreground">{label}</div>
      <div className="text-[15px] font-semibold">{value}</div>
      {children}
    </div>
  );
}

/** One transcript row. Remote text is rendered as escaped text, never as HTML. */
function TranscriptRow({ entry }: { entry: TranscriptEntry }) {
  const isPeer = entry.role === "peer_message";
  const isReply = entry.role === "local_reply";
  return (
    <div
      className={`rounded-xl border px-3 py-2 ${isPeer ? "border-border/60 bg-muted/30" : "border-primary/30 bg-card/40"}`}
      data-testid="transcript-entry"
      data-role={entry.role}
      data-side={entry.side}
    >
      <div className="flex items-center gap-2 flex-wrap mb-1">
        <Badge
          tone={isPeer ? "blue" : "green"}
          title={
            isPeer
              ? "Authored at the remote Phoenix installation"
              : "Produced by this installation's Agent"
          }
        >
          {transcriptRoleLabel(entry.role)}
        </Badge>
        <Badge tone="gray">{entry.kind}</Badge>
        {entry.status && <Badge tone={tone(entry.status)}>{entry.status}</Badge>}
        {entry.sender_id && (
          <span className="text-xs text-muted-foreground font-mono">{entry.sender_id}</span>
        )}
        {hasTime(entry.created_at) && (
          <span className="text-xs text-muted-foreground ml-auto">
            <Clock className="size-2.5 inline" /> {clockTime(entry.created_at)}
          </span>
        )}
      </div>

      {entry.text ? (
        <div className="text-[12px] leading-relaxed whitespace-pre-wrap break-words">
          {entry.text}
        </div>
      ) : (
        <div className="text-xs text-muted-foreground italic">No text on this entry.</div>
      )}

      {/* Tool receipts are shown as activity, never as the Agent's own words. */}
      {entry.tool_calls && entry.tool_calls.length > 0 && (
        <div className="mt-1.5 space-y-1">
          {entry.tool_calls.map((call) => (
            <div
              key={call.id ?? call.name ?? "tool"}
              className="flex items-center gap-1.5 text-xs text-muted-foreground"
            >
              <Wrench className="size-2.5" />
              <span className="font-mono">{call.name ?? "tool"}</span>
              {call.status && <Badge tone={tone(call.status)}>{call.status}</Badge>}
            </div>
          ))}
        </div>
      )}

      {entry.latency_ms != null && (
        <div className="mt-1 text-xs text-muted-foreground">{entry.latency_ms} ms</div>
      )}

      {/* One row per recipient: a fan-out is not a single delivery claim. */}
      {entry.deliveries.length > 0 && (
        <div className="mt-1.5 flex flex-wrap gap-1">
          {entry.deliveries.map((delivery) => (
            <Badge
              key={delivery.recipient_id ?? "recipient"}
              tone={tone(delivery.status)}
              title={delivery.error ?? undefined}
            >
              {delivery.recipient_id ?? "recipient"}: {delivery.status ?? "not reported"}
            </Badge>
          ))}
        </div>
      )}

      {entry.delivery_error && (
        <div className="mt-1 text-xs text-destructive flex items-center gap-1">
          <AlertTriangle className="size-2.5" /> {entry.delivery_error}
        </div>
      )}

      {isReply && entry.run_id && (
        <div className="mt-1 text-xs text-muted-foreground font-mono">
          run {entry.run_id}
          {entry.thread_id ? ` · thread ${entry.thread_id}` : ""}
        </div>
      )}
    </div>
  );
}

function useTurnRead<T>(read: () => Promise<T>) {
  const result = useAsyncRead({ load: read, deps: [read], keepPrevious: true });
  const data =
    result.read.state === "ok"
      ? result.read.value
      : result.read.state === "error"
        ? (result.read.previous ?? null)
        : null;
  const loading =
    result.read.state === "loading" || (result.read.state === "ok" && result.read.stale === true);
  const error = result.read.state === "error" ? result.read.reason : null;
  return { data, loading, error, load: result.reload };
}

function TurnForensics({ conversationId, runId }: { conversationId: string; runId: string }) {
  const read = useCallback(() => getTurnForensics(conversationId, runId), [conversationId, runId]);
  const { data: turn, loading, error, load } = useTurnRead<TranscriptTurn>(read);

  return (
    <StateBoundary
      loading={loading}
      error={error ? `Turn detail: ${error}` : null}
      onRetry={() => load()}
      skeleton={<SkeletonList rows={3} />}
    >
      {turn && (
        <div className="space-y-3">
          <div>
            <h4 className="text-xs font-semibold mb-1">Turn messages</h4>
            {/* The turn route answers an ARRAY of message rows. Only the
                fields it really carries are shown; nothing is summed here. */}
            <div className="grid gap-2 md:grid-cols-3">
              <Metric label="Messages" value={turn.count} />
              <Metric
                label="Conversation"
                value={<span className="text-xs font-mono">{turn.conversation_id}</span>}
              />
              <Metric
                label="Run"
                value={<span className="text-xs font-mono">{turn.run_id}</span>}
              />
            </div>
          </div>

          {/* A bound is stated only when the server states it. */}
          {turn.events_truncated === true && (
            <Notice message="The server marked this turn's stored list as bounded, so it is only partially rendered." />
          )}

          <div className="space-y-1.5">
            <h4 className="text-xs font-semibold">Stored messages</h4>
            <StateBoundary
              empty={turn.messages.length === 0}
              emptyState={
                <EmptyState
                  title="No messages stored for this turn"
                  hint="The ledger returned no message row for this run. This is not proof the turn produced no output."
                />
              }
            >
              <div className="space-y-1.5">
                {turn.messages.map((entry) => (
                  <TranscriptRow key={entry.entry_id || JSON.stringify(entry)} entry={entry} />
                ))}
              </div>
            </StateBoundary>
          </div>
        </div>
      )}
    </StateBoundary>
  );
}

/** Counted-by-server histogram. Renders nothing for an empty map rather than a blank card. */
function Histogram({ title, data }: { title: string; data: Record<string, number> }) {
  const entries = Object.entries(data).sort((a, b) => b[1] - a[1]);
  if (!entries.length) {
    return (
      <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
        <div className="text-xs uppercase tracking-wide text-muted-foreground mb-1">{title}</div>
        <div className="text-xs text-muted-foreground italic">Nothing recorded.</div>
      </div>
    );
  }
  return (
    <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
      <div className="text-xs uppercase tracking-wide text-muted-foreground mb-1">{title}</div>
      <div className="space-y-0.5">
        {entries.map(([key, count]) => (
          <div key={key} className="flex items-center justify-between gap-2 text-xs">
            <span className="font-mono truncate">{key}</span>
            <span className="text-muted-foreground shrink-0">{count}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

function TracePanel({ conversationId, runId }: { conversationId: string; runId: string }) {
  const read = useCallback(() => getTurnTrace(conversationId, runId), [conversationId, runId]);
  const { data, loading, error, load } = useTurnRead<TurnTrace>(read);

  return (
    <StateBoundary
      loading={loading}
      error={error ? `Behaviour trace: ${error}` : null}
      onRetry={() => load()}
      skeleton={<SkeletonList rows={2} />}
    >
      {data && (
        <div className="space-y-1.5">
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-xs font-semibold">Behaviour trace</span>
            <Badge tone="gray">{data.count} events</Badge>
          </div>
          {/* The Gateway's own note is shown rather than an invented empty state: an
              empty trace list is not proof the turn did nothing. */}
          {data.count === 0 ? (
            <EmptyState title="No behaviour traces recorded" hint={data.note} />
          ) : (
            <div className="space-y-1 max-h-72 overflow-y-auto pr-1">
              {data.trace.map((event) => (
                <div
                  key={String(event.event_id ?? event.seq ?? JSON.stringify(event))}
                  className="rounded-lg border border-border/60 bg-card/30 px-2 py-1.5"
                >
                  <div className="flex items-center gap-2 flex-wrap text-xs">
                    <Badge tone="gray">{event.kind ?? "kind not reported"}</Badge>
                    {event.seq != null && (
                      <span className="text-muted-foreground ml-auto">#{event.seq}</span>
                    )}
                    {event.at && (
                      <span className="text-muted-foreground">
                        {clockTime(event.at) ?? event.at}
                      </span>
                    )}
                  </div>
                  <div className="text-xs font-mono text-muted-foreground mt-0.5 break-words">
                    {Object.keys(event.body).length === 0
                      ? "no payload"
                      : JSON.stringify(event.body)}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </StateBoundary>
  );
}

export function ExternalAlphaSection({ chatOnly = false }: { chatOnly?: boolean } = {}) {
  const [tab, setTab] = useState<SubTab>("conversations");
  const [index, setIndex] = useState<TranscriptIndexEntry[]>([]);
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [transcript, setTranscript] = useState<Transcript | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [indexError, setIndexError] = useState<string | null>(null);
  const [transcriptError, setTranscriptError] = useState<string | null>(null);
  const [notice] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [live, setLive] = useState(false);
  const [events, setEvents] = useState<PeerEvent[]>([]);
  const [eventsError, setEventsError] = useState<string | null>(null);
  const [eventsReadAt, setEventsReadAt] = useState<string | null>(null);
  const [analytics, setAnalytics] = useState<TranscriptAnalytics | null>(null);
  const [analyticsError, setAnalyticsError] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchResults, setSearchResults] = useState<TranscriptSearchResult | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  // Two searches can be in flight; only the newest may write its answer.
  const searchGeneration = useRef(0);
  const [exporting, setExporting] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);
  // The Phoenix Link panel treats an unavailable identity as "optional", so a
  // real identity failure (500, or a 503 the server explained) would otherwise
  // be silent. An unconfigured link is not a failure and publishes nothing.
  const linkIdentityFailure = useSyncExternalStore(
    subscribePhoenixLinkIdentityFailure,
    getPhoenixLinkIdentityFailure,
    getPhoenixLinkIdentityFailure,
  );

  const refresh = useCallback(async (quiet = false) => {
    if (!quiet) setRefreshing(true);
    try {
      const next = await listTranscripts();
      setIndex(next.transcripts);
      setEnabled(next.enabled);
      setIndexError(null);
    } catch (cause) {
      // A failed request must surface, never degrade into an empty list.
      setIndexError(errMsg(cause));
    } finally {
      setLoading(false);
      if (!quiet) setRefreshing(false);
    }
  }, []);

  const loadTranscript = useCallback(async (conversationId: string) => {
    try {
      setTranscript(await getTranscript(conversationId));
      setTranscriptError(null);
    } catch (cause) {
      setTranscriptError(errMsg(cause));
    }
  }, []);

  const retryTranscript = useCallback(() => {
    if (selectedId) void loadTranscript(selectedId);
  }, [selectedId, loadTranscript]);

  // GET /peer-network/events is a JSON snapshot, not a stream. Read it now and
  // re-read it while auto-refresh is on; the timer is always cleared on unmount.
  const refreshEvents = useCallback(async () => {
    try {
      const snapshot = await listPeerEvents();
      setEvents(snapshot.events);
      setEventsReadAt(new Date().toISOString());
      setEventsError(null);
    } catch (cause) {
      setEventsError(errMsg(cause));
    }
  }, []);

  useEffect(
    () =>
      pollWhileVisible(
        () => {
          void refresh();
        },
        () => {
          void refresh(true);
        },
        10000,
      ),
    [refresh],
  );

  // Analytics is loaded lazily on first use of the Overview tab, so opening the
  // tab does not pay for counts nobody is looking at. A retry clears the error,
  // which re-arms this effect; the error itself stops a failed read from looping.
  useEffect(() => {
    if (tab !== "overview" || analytics !== null || analyticsError !== null) return;
    let cancelled = false;
    void (async () => {
      try {
        const next = await getTranscriptAnalytics();
        if (!cancelled) {
          setAnalytics(next);
          setAnalyticsError(null);
        }
      } catch (cause) {
        if (!cancelled) setAnalyticsError(errMsg(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [tab, analytics, analyticsError]);

  const runSearch = useCallback(async () => {
    const generation = ++searchGeneration.current;
    setSearching(true);
    // The previous query's hits are not this query's answer: clear them
    // before the read so neither a running search nor a failed one leaves
    // them on screen under a new question.
    setSearchResults(null);
    setSearchError(null);
    try {
      // Only `q` and `limit`: the route ignores conversation and direction
      // filters, so sending them would imply a scoping the server never applies.
      const next = await searchTranscripts({ q: searchQuery });
      if (searchGeneration.current !== generation) return;
      setSearchResults(next);
    } catch (cause) {
      if (searchGeneration.current !== generation) return;
      setSearchError(errMsg(cause));
    } finally {
      // A stale attempt must not clear the spinner of the search still running.
      if (searchGeneration.current === generation) setSearching(false);
    }
  }, [searchQuery]);

  // A different selection invalidates the previous transcript; adjusting it
  // during render (React's derived-state pattern) clears it before commit.
  const [loadedTranscriptFor, setLoadedTranscriptFor] = useState(selectedId);
  if (selectedId !== loadedTranscriptFor) {
    setLoadedTranscriptFor(selectedId);
    // Showing the previous conversation's transcript under a new selection
    // would attribute one conversation's messages to another.
    setTranscript(null);
    setTranscriptError(null);
  }

  useEffect(() => {
    if (!selectedId) return;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await loadTranscript(selectedId);
    })();
  }, [loadTranscript, selectedId]);

  // The events snapshot is read when its tab opens, then re-read every 10 s
  // only while auto-refresh is on. The interval is cleared on unmount, on tab
  // change, or when auto-refresh is switched off.
  useEffect(() => {
    if (!live && tab !== "timeline") return;
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await refreshEvents();
    })();
    if (!live) return;
    // Auto-refresh polls every 10 s while its tab is open; the poll is cleared
    // while the document is hidden and catches up when it is shown again.
    return followVisibility(
      () => window.setInterval(() => void refreshEvents(), 10000),
      () => {
        void refreshEvents();
      },
    );
  }, [live, refreshEvents, tab]);

  const filtered = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return index;
    return index.filter((entry) =>
      [entry.conversation_id, entry.peer_id ?? "", entry.state ?? ""]
        .join(" ")
        .toLowerCase()
        .includes(needle),
    );
  }, [index, search]);

  const replyRuns = useMemo(
    () =>
      transcript
        ? transcript.entries.flatMap((entry) =>
            entry.role === "local_reply" && entry.run_id ? [entry.run_id] : [],
          )
        : [],
    [transcript],
  );

  const exportSelected = useCallback(async () => {
    if (!selectedId) return;
    setExporting(true);
    setExportError(null);
    try {
      const payload = await exportTranscript(selectedId);
      const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `alpha-peer-transcript-${selectedId}.json`;
      anchor.click();
      window.setTimeout(() => URL.revokeObjectURL(url), OBJECT_URL_REVOKE_MS);
    } catch (cause) {
      setExportError(errMsg(cause));
    } finally {
      setExporting(false);
    }
  }, [selectedId]);

  const selectTab = (id: string) => {
    const next = SUB_TABS.find((entry) => entry.id === id);
    if (next) setTab(next.id);
  };

  /* A count appears only when its list actually arrived: an absent list is not a
     count of zero. */
  const tabCounts: Record<SubTab, number | null> = {
    overview: null,
    conversations: loading || indexError ? null : index.length,
    search: searchResults ? searchResults.count : null,
    timeline: eventsReadAt ? events.length : null,
    forensics: selectedId && transcript ? replyRuns.length : null,
  };
  const tabItems = SUB_TABS.map((entry) => ({ ...entry, count: tabCounts[entry.id] }));

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="External Phoenix"
          description="Every conversation this Phoenix exchanged with another Phoenix installation, with the local reply to each remote message."
          actions={
            <>
              <Btn
                variant="ghost"
                onClick={() => void refresh()}
                disabled={refreshing}
                title="Re-read from the Gateway"
              >
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              {/* Guarded: exporting with no conversation selected would request an
                  empty id and surface a meaningless 404. */}
              {selectedId && (
                <Btn
                  variant="ghost"
                  onClick={() => void exportSelected()}
                  disabled={exporting}
                  title="Download the full transcript as JSON"
                >
                  <ArrowDownToLine className="size-3.5" /> Export
                </Btn>
              )}
            </>
          }
          tabs={
            !chatOnly ? (
              <PageTabs
                aria-label="External Phoenix domains"
                variant="segmented"
                items={tabItems}
                value={tab}
                onChange={selectTab}
              />
            ) : null
          }
        />

        {notice && <Notice message={notice} />}
        {indexError && (
          <ErrorBox message={`External Phoenix: ${indexError}`} onRetry={() => void refresh()} />
        )}
        {exportError && (
          <ErrorBox
            message={`Export failed: ${exportError}`}
            onRetry={() => void exportSelected()}
          />
        )}
        {linkIdentityFailure && (
          <ErrorBox
            message={`Phoenix Link identity: ${linkIdentityFailure}`}
            onRetry={() => void getPhoenixLinkIdentity()}
          />
        )}

        {/* Phoenix Link is the single home for external agent messaging. Other
            surfaces only link here; this panel owns identity, contacts and send. */}
        <PhoenixLinkPanel />

        {/* "Off" is not "empty". The plane defaults disabled. */}
        {enabled === false && (
          <Notice message="The Phoenix peer network is disabled on this installation (ALPHA_PEER_NETWORK_ENABLED is not set). An empty transcript below means the plane is off, not that no peers exist." />
        )}

        {!chatOnly && tab === "overview" && (
          <SectionTabPanel label={tabLabel("overview")} active={true} className="space-y-4">
            <SettingsCard
              title="Peer traffic"
              description="Server-counted totals across every cross-installation conversation. Nothing here is summed in the browser."
            >
              <div className="py-3">
                <StateBoundary
                  loading={analytics === null && analyticsError === null}
                  error={analyticsError ? `Overview: ${analyticsError}` : null}
                  onRetry={() => setAnalyticsError(null)}
                  skeleton={<SkeletonList rows={4} />}
                >
                  {analytics && (
                    <div className="space-y-3">
                      <div className="grid gap-2 md:grid-cols-4">
                        <Metric label="Messages stored" value={analytics.totals.messages ?? "—"}>
                          {analytics.totals.messages === undefined && (
                            <div className="text-xs text-muted-foreground">
                              not reported by server
                            </div>
                          )}
                        </Metric>
                        <Metric label="Conversations" value={analytics.conversations} />
                        <Metric label="Peers known" value={analytics.totals.peers ?? "—"}>
                          {analytics.totals.peers == null && (
                            <div className="text-xs text-muted-foreground">
                              not reported by server
                            </div>
                          )}
                        </Metric>
                        <Metric
                          label="History retained"
                          value={
                            analytics.retention_days === null ? "—" : `${analytics.retention_days}d`
                          }
                        >
                          {analytics.retention_days === null && (
                            <div className="text-xs text-muted-foreground">
                              retention not reported
                            </div>
                          )}
                        </Metric>
                      </div>
                      {!analytics.fts_available && (
                        <Notice message="The Gateway reported no full-text index, so search falls back to a bounded substring scan. Search still works but is not ranked and matches whole words only." />
                      )}
                    </div>
                  )}
                </StateBoundary>
              </div>
            </SettingsCard>

            {analytics && (
              <SettingsCard
                title="Breakdown"
                description="Histograms exactly as the Gateway counted them; a bucket that says nothing was recorded is not a failed read."
              >
                <div className="grid gap-2 md:grid-cols-2 xl:grid-cols-4 py-3">
                  <Histogram title="By direction" data={analytics.directions} />
                  <Histogram title="By status" data={analytics.statuses} />
                  <Histogram title="By topology" data={analytics.modes} />
                  <Histogram title="By kind" data={analytics.kinds} />
                </div>
              </SettingsCard>
            )}
          </SectionTabPanel>
        )}

        {!chatOnly && tab === "search" && (
          <SectionTabPanel label={tabLabel("search")} active={true} className="space-y-4">
            <SettingsCard
              title="Search peer transcripts"
              description="Every stored message the Gateway can find, across peer conversations. The server names how far its scan reached in the results."
            >
              <div className="space-y-2 py-3">
                <label className="block text-xs font-semibold" htmlFor="peer-transcript-search">
                  Search all peer conversations
                </label>
                <div className="flex items-end gap-2 flex-wrap">
                  <div className="flex-1 min-w-[16rem] relative">
                    <Search className="size-3.5 absolute left-2.5 top-2.5 text-muted-foreground" />
                    <input
                      id="peer-transcript-search"
                      className={`${inputCls} pl-8`}
                      placeholder="word, phrase, or any message body"
                      value={searchQuery}
                      onChange={(event) => setSearchQuery(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void runSearch();
                      }}
                    />
                  </div>
                  <Btn onClick={() => void runSearch()} disabled={searching}>
                    Search
                  </Btn>
                </div>
              </div>
            </SettingsCard>

            {(searching || searchError || searchResults) && (
              <SettingsCard
                title="Results"
                description="Matching messages as the search route returns them."
              >
                <div className="py-3">
                  <StateBoundary
                    loading={searching && searchResults === null}
                    error={searchError ? `Search: ${searchError}` : null}
                    onRetry={() => void runSearch()}
                    empty={searchResults !== null && searchResults.count === 0}
                    emptyState={
                      searchResults && searchResults.count === 0 ? (
                        <EmptyState
                          title={
                            searchResults.empty_query
                              ? "Type something to search"
                              : "No messages matched"
                          }
                          hint="A miss is not proof the message was never sent. Retention prunes delivered history after the reported window."
                        />
                      ) : null
                    }
                    skeleton={<SkeletonList rows={3} />}
                  >
                    {searchResults && searchResults.count > 0 && (
                      <div className="space-y-2">
                        <div className="flex items-center gap-2 flex-wrap">
                          <Badge tone="gray">{searchResults.count} results</Badge>
                        </div>
                        {/* The server's own bound, verbatim: a substring scan over
                            a capped window is not the whole history. */}
                        {searchResults.scan && (
                          <p className="text-xs text-muted-foreground">
                            Search is bounded: {searchResults.scan}. A miss is not proof the message
                            was never sent.
                          </p>
                        )}
                        <div className="space-y-1.5 max-h-[30rem] overflow-y-auto pr-1">
                          {searchResults.hits.map((hit) => (
                            <div
                              key={hit.message_id ?? JSON.stringify(hit)}
                              className="rounded-xl border border-border/60 bg-card/30 px-3 py-2 text-xs"
                              data-testid="search-hit"
                            >
                              <div className="flex items-center gap-2 flex-wrap mb-1">
                                <Badge tone="gray">{hit.peer_id ?? "peer not reported"}</Badge>
                                <span className="font-mono text-muted-foreground">
                                  {hit.conversation_id ?? "conversation not reported"}
                                </span>
                                {hit.created_at && (
                                  <span className="text-muted-foreground ml-auto">
                                    {clockTime(hit.created_at)}
                                  </span>
                                )}
                              </div>
                              <div className="whitespace-pre-wrap break-words">
                                {hit.text ?? "No text on this hit."}
                              </div>
                              <div className="mt-0.5 font-mono text-muted-foreground">
                                {hit.message_id ?? "message id not reported"}
                              </div>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                  </StateBoundary>
                </div>
              </SettingsCard>
            )}
          </SectionTabPanel>
        )}

        {tab === "conversations" && (
          <SectionTabPanel label={tabLabel("conversations")} active={true} className="space-y-4">
            <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_minmax(0,1.5fr)]">
              <SettingsCard
                title={`Conversations (${filtered.length})`}
                description="Every peer conversation the Gateway has stored for this installation."
              >
                <div className="space-y-2 py-3">
                  <div className="relative">
                    <Search className="size-3.5 absolute left-2.5 top-2.5 text-muted-foreground" />
                    <input
                      className={`${inputCls} pl-8`}
                      placeholder="Search conversations"
                      value={search}
                      onChange={(event) => setSearch(event.target.value)}
                      aria-label="Search cross-installation conversations"
                    />
                  </div>
                  <StateBoundary
                    loading={loading}
                    // Never claim "no conversations" over a failed read: the
                    // page-level error above owns that state.
                    empty={indexError === null && filtered.length === 0}
                    emptyState={
                      <EmptyState
                        title={
                          index.length === 0
                            ? "No cross-installation conversations"
                            : "No conversations match that search"
                        }
                        hint="This is not proof that no peer is reachable. Pair an installation in the Phoenix Network tab, then send a message."
                      />
                    }
                    skeleton={
                      <div className="space-y-2">
                        <p className="text-xs text-muted-foreground">
                          Reading cross-installation conversations between this Phoenix and other
                          Phoenix installations.
                        </p>
                        <SkeletonList rows={5} />
                      </div>
                    }
                  >
                    <div className="space-y-1.5">
                      {filtered.map((entry) => (
                        <button
                          key={entry.conversation_id}
                          type="button"
                          onClick={() => setSelectedId(entry.conversation_id)}
                          className={`w-full text-left rounded-xl border px-3 py-2 ${
                            selectedId === entry.conversation_id
                              ? "border-primary/50 bg-card/60"
                              : "border-border/60 bg-card/30"
                          }`}
                        >
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-[12px] font-semibold font-mono">
                              {entry.conversation_id}
                            </span>
                            {entry.state && <Badge tone={tone(entry.state)}>{entry.state}</Badge>}
                          </div>
                          <div className="text-xs text-muted-foreground mt-1 flex items-center gap-2 flex-wrap">
                            <span className="font-mono">{peerLabel(entry.peer_id)}</span>
                            <span>
                              ·{" "}
                              {entry.messages === null
                                ? "message count not reported"
                                : `${entry.messages} messages`}
                            </span>
                            {entry.updated_at && (
                              <span>· updated {clockTime(entry.updated_at)}</span>
                            )}
                          </div>
                        </button>
                      ))}
                    </div>
                  </StateBoundary>
                </div>
              </SettingsCard>

              <SettingsCard
                title="Transcript"
                description="One conversation at a time. Remote messages and this installation's replies stay separately labelled."
              >
                <div className="space-y-2 py-3">
                  {!selectedId ? (
                    <EmptyState
                      title="Select a conversation"
                      hint="Its full cross-installation transcript appears here, newest last."
                    />
                  ) : (
                    <>
                      {transcript && (
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-[12px] font-semibold">
                            {conversationTitle(transcript, selectedId)}
                          </span>
                          <Badge tone="blue">{peerLabel(transcript.peer_id)}</Badge>
                          <Badge tone="gray">{transcript.count} messages</Badge>
                        </div>
                      )}
                      {/* A bounded response must say it is bounded. */}
                      {transcript && transcript.truncated === true && (
                        <Notice message="This transcript is longer than the read limit, so it is only partially shown. Export it for the complete record." />
                      )}
                      <StateBoundary
                        loading={transcript === null && transcriptError === null}
                        error={transcriptError ? `Transcript: ${transcriptError}` : null}
                        onRetry={retryTranscript}
                        empty={transcript !== null && transcript.entries.length === 0}
                        emptyState={
                          <EmptyState
                            title="No transcript entries"
                            hint="An empty transcript means nothing was recorded for this conversation. It is not proof that no message was exchanged."
                          />
                        }
                        skeleton={<SkeletonList rows={4} />}
                      >
                        <div className="space-y-1.5 max-h-[32rem] overflow-y-auto pr-1">
                          {(transcript?.entries ?? []).map((entry) => (
                            <TranscriptRow key={entry.entry_id} entry={entry} />
                          ))}
                        </div>
                      </StateBoundary>
                    </>
                  )}
                </div>
              </SettingsCard>
            </div>
          </SectionTabPanel>
        )}

        {!chatOnly && tab === "timeline" && (
          <SectionTabPanel label={tabLabel("timeline")} active={true} className="space-y-4">
            <SettingsCard
              title="Peer events"
              description="GET /api/peer-network/events is a JSON snapshot of the peer-event ledger, not a stream. It is read once on open and re-read every 10 seconds while auto-refresh is on."
            >
              <div className="space-y-2 py-3">
                <div className="flex items-center gap-2 flex-wrap">
                  <Btn
                    variant={live ? "primary" : "ghost"}
                    onClick={() => setLive((previous) => !previous)}
                  >
                    <CircleDot className="size-3.5" />{" "}
                    {live ? "Auto-refresh — stop" : "Auto-refresh"}
                  </Btn>
                  <Badge tone={live ? "green" : "gray"}>
                    {live ? "Re-reading every 10s" : "Snapshot only"}
                  </Badge>
                  <Badge tone="gray">{events.length} events</Badge>
                  {eventsReadAt && (
                    <span className="text-xs text-muted-foreground">
                      read {clockTime(eventsReadAt)}
                    </span>
                  )}
                  <Btn variant="ghost" onClick={() => void refreshEvents()}>
                    <RefreshCw className="size-3.5" /> Re-read
                  </Btn>
                </div>
                {eventsError && (
                  <ErrorBox
                    message={`Peer events: ${eventsError}`}
                    onRetry={() => void refreshEvents()}
                  />
                )}
                <StateBoundary
                  empty={events.length === 0}
                  emptyState={
                    <EmptyState
                      title="No peer events recorded"
                      hint="The ledger holds no peer_event record. That is not proof no peer traffic happened; this route only exposes what was journaled."
                    />
                  }
                >
                  <div className="space-y-1 max-h-[28rem] overflow-y-auto pr-1">
                    {events
                      .slice()
                      .reverse()
                      .map((event) => (
                        <div
                          key={event.id ?? JSON.stringify(event)}
                          className="rounded-xl border border-border/60 bg-card/30 px-3 py-1.5"
                        >
                          <div className="flex items-center gap-2 flex-wrap text-xs">
                            <Badge tone="blue">{event.state ?? "state not reported"}</Badge>
                            {event.id && (
                              <span className="font-mono text-muted-foreground">{event.id}</span>
                            )}
                            {event.updated_at && (
                              <span className="text-muted-foreground ml-auto">
                                {clockTime(event.updated_at)}
                              </span>
                            )}
                          </div>
                          <div className="text-xs font-mono mt-0.5 break-words text-muted-foreground">
                            {Object.keys(event.body).length === 0
                              ? "no payload"
                              : JSON.stringify(event.body)}
                          </div>
                        </div>
                      ))}
                  </div>
                </StateBoundary>
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}

        {!chatOnly && tab === "forensics" && (
          <SectionTabPanel label={tabLabel("forensics")} active={true} className="space-y-4">
            <SettingsCard
              title="Local Agent turns"
              description="One local turn in full: events, tool calls, tokens, behaviour traces and errors. Nothing here is proof a remote message was ignored."
            >
              <div className="space-y-3 py-3">
                {!selectedId ? (
                  <EmptyState
                    title="Select a conversation first"
                    hint="Forensics shows one local Agent turn in full: events, tool calls, tokens and errors."
                  />
                ) : replyRuns.length === 0 ? (
                  <EmptyState
                    title="No local Agent turns in this conversation"
                    hint="Nothing here is proof the remote message was ignored. A peer only starts a local turn when the operator granted that peer auto-reply."
                  />
                ) : (
                  <>
                    <div className="flex items-center gap-2 flex-wrap">
                      <Network className="size-3.5 text-muted-foreground" />
                      <span className="text-xs font-semibold">
                        Local turns ({replyRuns.length})
                      </span>
                    </div>
                    {replyRuns.map((runId) => (
                      <div key={runId} className="space-y-2 rounded-xl border border-border/60 p-3">
                        <div className="text-xs font-mono text-muted-foreground">{runId}</div>
                        <TurnForensics conversationId={selectedId} runId={runId} />
                        {/* The deeper layer: per-span behaviour, tool outcomes and
                            error codes, which the conversation feed does not carry. */}
                        <TracePanel conversationId={selectedId} runId={runId} />
                      </div>
                    ))}
                  </>
                )}
              </div>
            </SettingsCard>
          </SectionTabPanel>
        )}
      </div>
    </div>
  );
}
