"use client";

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
import React, { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import {
  AlertTriangle,
  ArrowDownToLine,
  CircleDot,
  Clock,
  Coins,
  Network,
  RefreshCw,
  Search,
  Wrench,
} from "lucide-react";
import { Badge, Btn, EmptyState, ErrorBox, Notice, SkeletonList, inputCls } from "@/components/ui";
import { PageHeader, PageTabs, SettingsCard, StateBoundary } from "@/components/patterns";
import {
  exportTranscript,
  getTranscript,
  getTranscriptAnalytics,
  getTurnForensics,
  getTurnTrace,
  isTranscriptEvent,
  listTranscripts,
  searchTranscripts,
  subscribePeerEvents,
  transcriptRoleLabel,
  type PeerStreamEvent,
  type Transcript,
  type TranscriptAnalytics,
  type TranscriptEntry,
  type TranscriptIndexEntry,
  type TranscriptSearchResult,
  type TranscriptTurnDetail,
  type TurnTrace,
} from "@/lib/external-alpha";
import { PhoenixLinkPanel } from "./PhoenixLinkPanel";
import {
  getPhoenixLinkIdentity,
  getPhoenixLinkIdentityFailure,
  subscribePhoenixLinkIdentityFailure,
} from "@/lib/phoenix-link";
import { errMsg } from "@/lib/http";
import { clockTime, hasTime } from "@/lib/time";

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

/** One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel. */
function TabPanel({ id, children }: { id: SubTab; children: React.ReactNode }) {
  return (
    <div role="tabpanel" aria-label={tabLabel(id)} className="space-y-4">
      {children}
    </div>
  );
}

function tone(value: string | null): "green" | "amber" | "red" | "gray" | "blue" {
  if (value === "delivered" || value === "read" || value === "success" || value === "paired") return "green";
  if (value === "failed" || value === "error" || value === "blocked" || value === "interrupted") return "red";
  if (value === "queued" || value === "pending" || value === "running") return "amber";
  if (value === "delivering" || value === "peer_message") return "blue";
  return "gray";
}

function peerName(entry: TranscriptIndexEntry | Transcript): string {
  const peer = entry.peer;
  if (peer.name) return peer.name;
  if (peer.agent_id) return peer.agent_id;
  // No fabricated identity: a removed peer reads as unknown, not as blank space.
  return "Peer not reported";
}

/**
 * The conversation's own title, coerced.
 *
 * `transcript.conversation` is a raw record, so `title` is `unknown` — reading it
 * directly would render an object as a React child. Falls back to the id rather
 * than to an empty heading.
 */
function conversationTitle(transcript: Transcript, conversationId: string): string {
  const title = transcript.conversation.title;
  return typeof title === "string" && title.trim() ? title : conversationId;
}

/** One labelled metric tile. The optional child is the honesty note. */
function Metric({ label, value, children }: { label: string; value: React.ReactNode; children?: React.ReactNode }) {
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
        <Badge tone={isPeer ? "blue" : "green"} title={isPeer ? "Authored at the remote Phoenix installation" : "Produced by this installation's Agent"}>
          {transcriptRoleLabel(entry.role)}
        </Badge>
        <Badge tone="gray">{entry.kind}</Badge>
        {entry.status && <Badge tone={tone(entry.status)}>{entry.status}</Badge>}
        {entry.sender_id && <span className="text-xs text-muted-foreground font-mono">{entry.sender_id}</span>}
        {hasTime(entry.created_at) && (
          <span className="text-xs text-muted-foreground ml-auto">
            <Clock className="size-2.5 inline" /> {clockTime(entry.created_at)}
          </span>
        )}
      </div>

      {entry.text ? (
        <div className="text-[12px] leading-relaxed whitespace-pre-wrap break-words">{entry.text}</div>
      ) : (
        <div className="text-xs text-muted-foreground italic">No text on this entry.</div>
      )}

      {/* Tool receipts are shown as activity, never as the Agent's own words. */}
      {entry.tool_calls && entry.tool_calls.length > 0 && (
        <div className="mt-1.5 space-y-1">
          {entry.tool_calls.map((call) => (
            <div key={call.id ?? call.name ?? "tool"} className="flex items-center gap-1.5 text-xs text-muted-foreground">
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
            <Badge key={delivery.recipient_id ?? "recipient"} tone={tone(delivery.status)} title={delivery.error ?? undefined}>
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

function TurnForensics({ conversationId, runId }: { conversationId: string; runId: string }) {
  const [turn, setTurn] = useState<TranscriptTurnDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setTurn(await getTurnForensics(conversationId, runId));
      setError(null);
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setLoading(false);
    }
  }, [conversationId, runId]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <StateBoundary
      loading={loading}
      error={error ? `Turn detail: ${error}` : null}
      onRetry={() => void load()}
      skeleton={<SkeletonList rows={3} />}
    >
      {turn && (
        <div className="space-y-3">
          <div>
            <h4 className="text-xs font-semibold mb-1">Turn summary</h4>
            <div className="grid gap-2 md:grid-cols-4">
              <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
                <div className="text-xs uppercase tracking-wide text-muted-foreground">Status</div>
                <Badge tone={tone(turn.status)}>{turn.status ?? "not reported"}</Badge>
              </div>
              <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
                <div className="text-xs uppercase tracking-wide text-muted-foreground">Model</div>
                <div className="text-xs font-mono">{turn.model_name ?? "not reported"}</div>
              </div>
              <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
                <div className="text-xs uppercase tracking-wide text-muted-foreground flex items-center gap-1">
                  <Coins className="size-2.5" /> Tokens
                </div>
                <div className="text-xs">
                  {turn.total_tokens} total · {turn.total_input_tokens} in / {turn.total_output_tokens} out
                </div>
                <div className="text-xs text-muted-foreground">{turn.llm_call_count} model calls</div>
              </div>
              <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
                <div className="text-xs uppercase tracking-wide text-muted-foreground">Messages</div>
                <div className="text-xs">{turn.message_count}</div>
              </div>
            </div>
          </div>

          {Object.keys(turn.token_usage_by_model).length > 0 && (
            <div className="rounded-xl border border-border/60 bg-card/40 px-3 py-2">
              <div className="text-xs uppercase tracking-wide text-muted-foreground mb-1">Tokens by model</div>
              {Object.entries(turn.token_usage_by_model).map(([model, counts]) => (
                <div key={model} className="text-xs font-mono flex justify-between gap-2">
                  <span>{model}</span>
                  <span>
                    {counts.total_tokens} ({counts.input_tokens} in / {counts.output_tokens} out)
                  </span>
                </div>
              ))}
            </div>
          )}

          {turn.error && <ErrorBox message={`Run reported an error: ${turn.error}`} />}

          {/* Truncation is stated, never implied. */}
          {turn.events_truncated && (
            <Notice
              message={`Showing ${turn.events_shown} of ${turn.events_total} stored events. This turn is only partially rendered; the full stream is on the run inspector.`}
            />
          )}

          <div className="space-y-1.5">
            <h4 className="text-xs font-semibold">Stored events</h4>
            <StateBoundary
              empty={turn.events.length === 0}
              emptyState={
                <EmptyState
                  title="No local events stored"
                  hint="The run may predate event persistence, or its history may have been pruned. This is not proof the turn produced no output."
                />
              }
            >
              <div className="space-y-1.5">
                {turn.events.map((event) => (
                  <TranscriptRow key={event.entry_id} entry={event} />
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
  const [data, setData] = useState<TurnTrace | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setData(await getTurnTrace(conversationId, runId));
      setError(null);
    } catch (cause) {
      setError(errMsg(cause));
    } finally {
      setLoading(false);
    }
  }, [conversationId, runId]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <StateBoundary
      loading={loading}
      error={error ? `Behaviour trace: ${error}` : null}
      onRetry={() => void load()}
      skeleton={<SkeletonList rows={2} />}
    >
      {data && (
        <div className="space-y-1.5">
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-xs font-semibold">Behaviour trace</span>
            <Badge tone="gray">{data.count} envelopes</Badge>
            {data.has_more && <Badge tone="amber">more available</Badge>}
          </div>
          {/* The Gateway's own note is shown rather than an invented empty state: an
              empty trace list is not proof the turn did nothing. */}
          {data.count === 0 ? (
            <EmptyState title="No behaviour traces recorded" hint={data.note} />
          ) : (
            <div className="space-y-1 max-h-72 overflow-y-auto pr-1">
              {data.traces.map((trace, index) => (
                <div key={`${trace.event_id ?? trace.seq ?? "t"}-${index}`} className="rounded-lg border border-border/60 bg-card/30 px-2 py-1.5">
                  <div className="flex items-center gap-2 flex-wrap text-xs">
                    <Badge tone={(trace.severity === "error" || trace.severity === "fatal") ? "red" : "gray"}>{trace.severity ?? "not reported"}</Badge>
                    <span className="font-mono">{trace.event_type ?? "unknown"}</span>
                    {trace.agent_name && <span className="text-muted-foreground">{trace.agent_name}</span>}
                    {trace.node && <span className="text-muted-foreground font-mono">{trace.node}</span>}
                    {trace.seq != null && <span className="text-muted-foreground ml-auto">#{trace.seq}</span>}
                  </div>
                  <div className="text-xs font-mono text-muted-foreground mt-0.5 break-words">
                    {trace.payload_bytes != null ? `${trace.payload_bytes} B` : ""}
                    {trace.payload_sha256 ? ` sha256:${trace.payload_sha256.slice(0, 12)}` : ""}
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
  const [notice, setNotice] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [live, setLive] = useState(false);
  const [events, setEvents] = useState<PeerStreamEvent[]>([]);
  const [gaps, setGaps] = useState<string[]>([]);
  const cleanupRef = useRef<(() => void) | null>(null);
  const [analytics, setAnalytics] = useState<TranscriptAnalytics | null>(null);
  const [analyticsError, setAnalyticsError] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchDirection, setSearchDirection] = useState<"inbound" | "outbound" | "">("");
  const [searchResults, setSearchResults] = useState<TranscriptSearchResult | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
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

  useEffect(() => {
    void refresh();
    // Polling is the fallback; the SSE reader below is the live path. The poll is
    // paused while the document is hidden so a backgrounded tab is not polling.
    const timer = window.setInterval(() => {
      if (!document.hidden) void refresh(true);
    }, 10000);
    return () => window.clearInterval(timer);
  }, [refresh]);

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
    setSearching(true);
    try {
      setSearchResults(
        await searchTranscripts({
          q: searchQuery,
          direction: searchDirection === "" ? null : searchDirection,
          conversation_id: selectedId,
        }),
      );
      setSearchError(null);
    } catch (cause) {
      setSearchError(errMsg(cause));
    } finally {
      setSearching(false);
    }
  }, [searchQuery, searchDirection, selectedId]);

  useEffect(() => {
    if (!selectedId) {
      setTranscript(null);
      setTranscriptError(null);
      return;
    }
    // Clear the previous conversation first: showing its transcript under a new
    // selection would attribute one conversation's messages to another.
    setTranscript(null);
    void loadTranscript(selectedId);
  }, [loadTranscript, selectedId]);

  // The live stream is opt-in and always cleaned up: a leaked reader holds a
  // Gateway connection open and the server-side queue then drops events.
  useEffect(() => {
    if (!live) return;
    const unsubscribe = subscribePeerEvents(
      (event) => {
        if (isTranscriptEvent(event.type)) {
          setEvents((previous) => [...previous.slice(-199), event]);
          void refresh(true);
          if (selectedId) void loadTranscript(selectedId);
        }
      },
      (event) => {
        setGaps((previous) => [
          ...previous.slice(-9),
          event.type === "stream.overflow"
            ? "Some live events were dropped because this client fell behind. The transcript below was re-fetched from the server."
            : "Live event history was reset. The transcript below was re-fetched from the server.",
        ]);
        void refresh(true);
      },
    );
    cleanupRef.current = unsubscribe;
    return () => {
      unsubscribe();
      cleanupRef.current = null;
    };
  }, [live, refresh, loadTranscript, selectedId]);

  const filtered = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return index;
    return index.filter((entry) =>
      [entry.title, entry.conversation_id, peerName(entry), ...entry.participants].join(" ").toLowerCase().includes(needle),
    );
  }, [index, search]);

  const replyRuns = useMemo(
    () =>
      transcript
        ? transcript.entries.flatMap((entry) => (entry.role === "local_reply" && entry.run_id ? [entry.run_id] : []))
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
      window.setTimeout(() => URL.revokeObjectURL(url), 5000);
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
    timeline: live || events.length > 0 ? events.length : null,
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
              <Btn variant="ghost" onClick={() => void refresh()} disabled={refreshing} title="Re-read from the Gateway">
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              {/* Guarded: exporting with no conversation selected would request an
                  empty id and surface a meaningless 404. */}
              {selectedId && (
                <Btn variant="ghost" onClick={() => void exportSelected()} disabled={exporting} title="Download the full transcript as JSON">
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
        {indexError && <ErrorBox message={`External Phoenix: ${indexError}`} onRetry={() => void refresh()} />}
        {exportError && <ErrorBox message={`Export failed: ${exportError}`} onRetry={() => void exportSelected()} />}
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
          <TabPanel id="overview">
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
                            <div className="text-xs text-muted-foreground">not reported by server</div>
                          )}
                        </Metric>
                        <Metric label="Conversations" value={analytics.conversations} />
                        <Metric label="Peers known" value={analytics.totals.peers ?? "—"}>
                          {analytics.totals.peers == null && (
                            <div className="text-xs text-muted-foreground">not reported by server</div>
                          )}
                        </Metric>
                        <Metric label="History retained" value={analytics.retention_days === null ? "—" : `${analytics.retention_days}d`}>
                          {analytics.retention_days === null && (
                            <div className="text-xs text-muted-foreground">retention not reported</div>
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
          </TabPanel>
        )}

        {!chatOnly && tab === "search" && (
          <TabPanel id="search">
            <SettingsCard
              title="Search peer transcripts"
              description="Every stored message the Gateway can find, across peer conversations. The quality of the match is named in the results."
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
                  <select
                    className={inputCls}
                    value={searchDirection}
                    onChange={(event) => setSearchDirection(event.target.value as "inbound" | "outbound" | "")}
                    aria-label="Filter search by direction"
                  >
                    <option value="">Both directions</option>
                    <option value="inbound">From peers</option>
                    <option value="outbound">Sent by this Phoenix</option>
                  </select>
                  <Btn onClick={() => void runSearch()} disabled={searching}>
                    Search
                  </Btn>
                </div>
                {selectedId && <div className="text-xs text-muted-foreground">Scoped to the selected conversation.</div>}
              </div>
            </SettingsCard>

            {(searching || searchError || searchResults) && (
              <SettingsCard title="Results" description="Newest match first, rendered exactly like the conversation transcript.">
                <div className="py-3">
                  <StateBoundary
                    loading={searching && searchResults === null}
                    error={searchError ? `Search: ${searchError}` : null}
                    onRetry={() => void runSearch()}
                    empty={searchResults !== null && searchResults.count === 0}
                    emptyState={
                      searchResults && searchResults.count === 0 ? (
                        <EmptyState
                          title={searchResults.empty_query ? "Type something to search" : "No messages matched"}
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
                          {/* Ranked FTS and a substring scan are different quality, so the
                              UI names which one ran rather than calling both "search". */}
                          <Badge tone={searchResults.fts_available ? "green" : "amber"}>
                            {searchResults.fts_available ? "ranked full-text" : "substring scan"}
                          </Badge>
                        </div>
                        <div className="space-y-1.5 max-h-[30rem] overflow-y-auto pr-1">
                          {searchResults.entries.map((entry) => (
                            <TranscriptRow key={entry.entry_id} entry={entry} />
                          ))}
                        </div>
                      </div>
                    )}
                  </StateBoundary>
                </div>
              </SettingsCard>
            )}
          </TabPanel>
        )}

        {tab === "conversations" && (
          <TabPanel id="conversations">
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
                        title={index.length === 0 ? "No cross-installation conversations" : "No conversations match that search"}
                        hint="This is not proof that no peer is reachable. Pair an installation in the Phoenix Network tab, then send a message."
                      />
                    }
                    skeleton={
                      <div className="space-y-2">
                        <p className="text-xs text-muted-foreground">
                          Reading cross-installation conversations between this Phoenix and other Phoenix installations.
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
                            selectedId === entry.conversation_id ? "border-primary/50 bg-card/60" : "border-border/60 bg-card/30"
                          }`}
                        >
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-[12px] font-semibold">{entry.title}</span>
                            <Badge tone="gray">{entry.mode}</Badge>
                            <Badge tone={tone(entry.status)}>{entry.status}</Badge>
                          </div>
                          <div className="text-xs text-muted-foreground mt-1 flex items-center gap-2 flex-wrap">
                            <span className="font-mono">{peerName(entry)}</span>
                            <span>· {entry.counts.messages} messages</span>
                            {entry.peer.trust && <Badge tone={tone(entry.peer.trust)}>{entry.peer.trust}</Badge>}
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
                    <EmptyState title="Select a conversation" hint="Its full cross-installation transcript appears here, newest last." />
                  ) : (
                    <>
                      {transcript && (
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-[12px] font-semibold">{conversationTitle(transcript, selectedId)}</span>
                          <Badge tone="blue">{peerName(transcript)}</Badge>
                          <Badge tone="gray">
                            {transcript.counts.messages} messages · {transcript.counts.turns} local turns
                          </Badge>
                        </div>
                      )}
                      {/* A bounded response must say it is bounded. */}
                      {transcript && transcript.truncated && (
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
          </TabPanel>
        )}

        {!chatOnly && tab === "timeline" && (
          <TabPanel id="timeline">
            <SettingsCard
              title="Live peer events"
              description="The Gateway's peer-network stream as it arrives. While the stream is off, only the conversation index re-reads (every 10 seconds) - events and transcripts stay as last read until you go live."
            >
              <div className="space-y-2 py-3">
                <div className="flex items-center gap-2 flex-wrap">
                  <Btn variant={live ? "primary" : "ghost"} onClick={() => setLive((previous) => !previous)}>
                    <CircleDot className="size-3.5" /> {live ? "Live — stop" : "Go live"}
                  </Btn>
                  <Badge tone={live ? "green" : "gray"}>{live ? "Streaming" : "Index polls every 10s"}</Badge>
                  <Badge tone="gray">{events.length} events</Badge>
                </div>
                {gaps.map((gap, position) => (
                  <Notice key={`${gap}-${position}`} message={gap} />
                ))}
                <StateBoundary
                  empty={events.length === 0}
                  emptyState={
                    <EmptyState
                      title="No live events yet"
                      hint="Go live to stream peer-network events from this Gateway. Events are buffered per process, so a reconnect may need a re-fetch."
                    />
                  }
                >
                  <div className="space-y-1 max-h-[28rem] overflow-y-auto pr-1">
                    {events
                      .slice()
                      .reverse()
                      .map((event, position) => (
                        <div key={`${event.seq ?? position}-${position}`} className="rounded-xl border border-border/60 bg-card/30 px-3 py-1.5">
                          <div className="flex items-center gap-2 flex-wrap text-xs">
                            <Badge tone="blue">{event.type}</Badge>
                            {event.seq != null && <span className="font-mono text-muted-foreground">#{event.seq}</span>}
                            {hasTime(event.at) && <span className="text-muted-foreground ml-auto">{clockTime(event.at)}</span>}
                          </div>
                          <div className="text-xs font-mono mt-0.5 break-words text-muted-foreground">
                            {Object.keys(event.data).length === 0 ? "no payload" : JSON.stringify(event.data)}
                          </div>
                        </div>
                      ))}
                  </div>
                </StateBoundary>
              </div>
            </SettingsCard>
          </TabPanel>
        )}

        {!chatOnly && tab === "forensics" && (
          <TabPanel id="forensics">
            <SettingsCard
              title="Local Agent turns"
              description="One local turn in full: events, tool calls, tokens, behaviour traces and errors. Nothing here is proof a remote message was ignored."
            >
              <div className="space-y-3 py-3">
                {!selectedId ? (
                  <EmptyState title="Select a conversation first" hint="Forensics shows one local Agent turn in full: events, tool calls, tokens and errors." />
                ) : replyRuns.length === 0 ? (
                  <EmptyState
                    title="No local Agent turns in this conversation"
                    hint="Nothing here is proof the remote message was ignored. A peer only starts a local turn when the operator granted that peer auto-reply."
                  />
                ) : (
                  <>
                    <div className="flex items-center gap-2 flex-wrap">
                      <Network className="size-3.5 text-muted-foreground" />
                      <span className="text-xs font-semibold">Local turns ({replyRuns.length})</span>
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
          </TabPanel>
        )}
      </div>
    </div>
  );
}

export default ExternalAlphaSection;
