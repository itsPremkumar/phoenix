"use client";

import type React from "react";
import { useCallback, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import {
  DataTablePage,
  PageHeader,
  PageTabs,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  NOT_REPORTED,
  Notice,
  SkeletonList,
  StatCard,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import { stampOr } from "@/lib/time";
import { COPIED_SHORT_MS } from "@/lib/timings";
import {
  canDecideApproval,
  canResumeApproval,
  decideApproval,
  expireApproval,
  fetchApprovalReview,
  fetchLearningGraph,
  fetchRecoveryRuns,
  fetchTools,
  fetchToolsets,
  fetchVisibleTools,
  type LearningGraph,
  type PendingApproval,
  type RecoveryRun,
  resumeApproval,
  resumeRun,
  revokeApproval,
  type SearchResults,
  searchSessions,
  type ToolSpec,
  type Toolset,
  type VisibleTools,
} from "@/lib/utilities";

/**
 * The utility surfaces: tool catalogue, cross-session search, the learning graph,
 * pending approvals and interrupted-run recovery.
 *
 * Each panel is one real domain and owns its own load and its own error: a dead
 * recovery endpoint must not make the tool catalogue look empty. Panels stay
 * mounted and are only hidden when inactive, so in-progress state (a typed
 * query, a note on an approval) survives a tab switch.
 */

type Panel = "tools" | "approvals" | "search" | "learning" | "recovery";

/**
 * Every domain this page owns, in the order the tab strip shows them. The
 * labels here are the tab labels *and* the panel labels, so the tablist and its
 * panels cannot drift apart; the blurb is the panel's one-line lead.
 */
const PANELS: { id: Panel; label: string; blurb: string }[] = [
  {
    id: "tools",
    label: "Tools",
    blurb: "Toolset groups, the tool catalogue and what the model can see",
  },
  {
    id: "approvals",
    label: "Approvals",
    blurb: "Pending tool calls: decide the exact call, then resume the run",
  },
  {
    id: "search",
    label: "Search",
    blurb: "Search past conversations and jump back to the message",
  },
  {
    id: "learning",
    label: "Learning",
    blurb: "What the agent has learned: skills, memories and their links",
  },
  {
    id: "recovery",
    label: "Recovery",
    blurb: "Runs interrupted mid-flight, with an explicit resume",
  },
];

/** The shared tab/panel label for one domain. */
function panelLabel(id: Panel): string {
  const entry = PANELS.find((candidate) => candidate.id === id);
  return entry ? entry.label : id;
}

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * `PageTabs` emits no DOM ids, so the panel is named by its tab label. Every
 * panel stays mounted and is only hidden when inactive.
 */
function UtilitiesPanel({
  id,
  active,
  children,
}: {
  id: Panel;
  active: boolean;
  children: React.ReactNode;
}) {
  const entry = PANELS.find((candidate) => candidate.id === id);
  return (
    <div
      role="tabpanel"
      hidden={!active}
      aria-label={panelLabel(id)}
      className="space-y-4 focus-visible:outline-none"
    >
      {entry ? <p className="text-xs text-agent-ink-secondary">{entry.blurb}</p> : null}
      {children}
    </div>
  );
}

function when(value: string | null | undefined): string {
  if (!value) return "not reported";
  return stampOr(value, "raw") ?? value;
}

function useListLoad<T>(fetcher: () => Promise<T[]>) {
  const [rows, setRows] = useState<T[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const load = useCallback(async () => {
    setLoading(true);
    try {
      setRows(await fetcher());
      setError(null);
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setLoading(false);
    }
  }, [fetcher]);
  useInitialLoad(load);
  return { rows, setRows, error, setError, loading, setLoading, load };
}

function useBusyAction(setError: (value: string | null) => void) {
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const runBusyAction = useCallback(
    async (id: string, work: () => Promise<void>) => {
      setBusy(id);
      setError(null);
      try {
        await work();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [setError],
  );
  return { notice, setNotice, busy, runBusyAction };
}

function ReloadRow({
  onClick,
  disabled,
  label = "Refresh",
  className,
}: {
  onClick: () => void;
  disabled?: boolean;
  label?: string;
  className?: string;
}) {
  return (
    <div className={className ? `flex justify-end ${className}` : "flex justify-end"}>
      <Btn variant="ghost" onClick={onClick} disabled={disabled}>
        {label}
      </Btn>
    </div>
  );
}

function ActionPanelShell({
  title,
  description,
  loading,
  error,
  notice,
  onReload,
  children,
}: {
  title: string;
  description: string;
  loading: boolean;
  error: string | null;
  notice: string | null;
  onReload: () => void;
  children: React.ReactNode;
}) {
  return (
    <SettingsCard title={title} description={description}>
      <div className="space-y-3 py-3">
        <ReloadRow onClick={onReload} disabled={loading} />
        {error && <ErrorBox message={error} onRetry={onReload} />}
        {notice && <Notice message={notice} tone="neutral" />}
        {loading ? <SkeletonList rows={2} /> : children}
      </div>
    </SettingsCard>
  );
}

/* ══ Tools ═════════════════════════════════════════════════════════ */

function ToolsPanel() {
  const [tools, setTools] = useState<ToolSpec[]>([]);
  const [toolsets, setToolsets] = useState<{ known: Toolset[]; active: Toolset[] }>({
    known: [],
    active: [],
  });
  const [visible, setVisible] = useState<VisibleTools | null>(null);
  // One error per read: a failed catalogue, group list or visibility read is
  // named as that read, never rendered as "0 registered" / "No toolsets".
  const [catalogueError, setCatalogueError] = useState<string | null>(null);
  const [groupsError, setGroupsError] = useState<string | null>(null);
  const [visibleError, setVisibleError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    // Independent reads: one rejection must not blank the two that answered.
    const [catalogue, groups, view] = await Promise.allSettled([
      fetchTools(),
      fetchToolsets(),
      fetchVisibleTools(),
    ]);
    if (catalogue.status === "fulfilled") {
      setTools(catalogue.value);
      setCatalogueError(null);
    } else {
      setCatalogueError(errMsg(catalogue.reason));
    }
    if (groups.status === "fulfilled") {
      setToolsets(groups.value);
      setGroupsError(null);
    } else {
      setGroupsError(errMsg(groups.reason));
    }
    if (view.status === "fulfilled") {
      setVisible(view.value);
      setVisibleError(null);
    } else {
      setVisibleError(errMsg(view.reason));
    }
    setLoading(false);
  }, []);

  useInitialLoad(load);

  const visibility = (name: string) => {
    if (!visible) return "not reported";
    if (visible.visible.includes(name)) return "visible";
    if (visible.deferred.includes(name)) return "behind the bridge";
    return "hidden";
  };

  const readErrors = (
    [
      ["The tool catalogue could not be read", catalogueError],
      ["The toolset groups could not be read", groupsError],
      ["The model-visible tool list could not be read", visibleError],
    ] as [string, string | null][]
  ).filter((entry): entry is [string, string] => entry[1] !== null);

  return (
    <div className="space-y-4">
      {readErrors.length > 0 && (
        <div className="space-y-1">
          {readErrors.map(([prefix, reason]) => (
            <ErrorBox key={prefix} message={`${prefix}: ${reason}`} onRetry={() => void load()} />
          ))}
        </div>
      )}

      <SettingsCard title="Toolsets">
        <ReloadRow onClick={() => void load()} disabled={loading} label="Reload" className="py-3" />
        {groupsError !== null && toolsets.known.length === 0 ? (
          <p className="py-3 text-xs text-agent-ink-secondary">
            The toolset groups could not be read, so this list is unavailable - not empty.
          </p>
        ) : toolsets.known.length === 0 ? (
          <p className="py-3 text-xs text-agent-ink-secondary">No toolsets are defined.</p>
        ) : (
          <ul className="space-y-1 py-3">
            {toolsets.known.map((group) => {
              const active = toolsets.active.find((entry) => entry.name === group.name);
              return (
                <li
                  key={group.name}
                  className="space-y-0.5 rounded-lg border border-agent-line-subtle px-2 py-1.5 text-xs"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={group.enabled ? "green" : "gray"}>
                      {group.enabled ? "enabled" : "disabled"}
                    </Badge>
                    <strong>{group.name}</strong>
                    <span className="text-agent-ink-secondary">
                      {active?.tools ? `${active.tools.length} tools` : "no active summary"}
                    </span>
                  </div>
                  {group.description && (
                    <p className="text-agent-ink-secondary">{group.description}</p>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </SettingsCard>

      <div className="space-y-2">
        <p className="text-xs text-agent-ink-secondary">
          {catalogueError ? "tool catalogue unavailable" : `${tools.length} registered`} ·{" "}
          {visible
            ? `${visible.visible.length} visible to the model`
            : "visible tools not reported"}{" "}
          · tool search <code>{visible?.tool_search ?? "not reported"}</code>
          {visible && visible.deferred.length > 0
            ? ` · ${visible.deferred.length} behind the bridge`
            : ""}
        </p>
        <DataTablePage
          caption="Tool catalogue"
          columns={[
            {
              id: "tool",
              header: "Tool",
              cell: (tool) => <span className="font-mono">{tool.name}</span>,
            },
            {
              id: "risk",
              header: "Risk",
              cell: (tool) => (
                <Badge tone={tool.risk === "read_only" ? "gray" : "amber"}>{tool.risk}</Badge>
              ),
            },
            {
              id: "description",
              header: "Description",
              cell: (tool) => tool.description,
              className: "text-agent-ink-secondary",
            },
            { id: "model", header: "Model", cell: (tool) => visibility(tool.name) },
          ]}
          rows={tools}
          rowKey={(tool) => tool.name}
          empty={
            catalogueError ? (
              <p>
                The tool catalogue is unavailable; an error is not evidence that no tools are
                registered.
              </p>
            ) : (
              <EmptyState
                title="No tools are registered"
                hint="An empty catalogue means the runtime listed no tool specs — a failure to read them is reported above instead."
              />
            )
          }
          loading={loading}
        />
      </div>
    </div>
  );
}

/* ══ Approvals ═════════════════════════════════════════════════════ */

function ApprovalsPanel() {
  const { rows, setRows, error, setError, loading, load } = useListLoad(fetchApprovalReview);
  const [notes, setNotes] = useState<Record<string, string>>({});
  /** Revoke reasons, keyed by approval id; revoke is refused without one. */
  const [revokeReasons, setRevokeReasons] = useState<Record<string, string>>({});
  const { notice, setNotice, busy, runBusyAction } = useBusyAction(setError);

  const decide = useCallback(
    async (row: PendingApproval, allow: boolean, scope: "once" | "session") => {
      await runBusyAction(row.id, async () => {
        const decided = await decideApproval(row.id, allow, scope, notes[row.id]);
        setRows((previous) => previous.map((entry) => (entry.id === decided.id ? decided : entry)));
        setNotice(
          allow
            ? `Decision saved for \`${row.tool}\` ${scope === "session" ? "with a session grant on resume" : "for this call"}. No tool has run yet; resume is a separate step.`
            : `Denial saved for \`${row.tool}\`. Resume will report the refusal without executing the denied call.`,
        );
        await load();
      });
    },
    [load, notes, runBusyAction, setNotice, setRows],
  );

  const resume = useCallback(
    async (row: PendingApproval) => {
      await runBusyAction(row.id, async () => {
        const resumed = await resumeApproval(row.id);
        if (resumed.run_id !== row.run_id || resumed.thread_id !== row.thread_id) {
          throw new Error(
            "The runtime returned continuation for a different run. Refresh before retrying.",
          );
        }
        setNotice(
          `The runtime completed continuation for \`${row.tool}\`. Inspect the run for its authoritative result.`,
        );
        await load();
      });
    },
    [load, runBusyAction, setNotice],
  );

  const revoke = useCallback(
    async (row: PendingApproval) => {
      await runBusyAction(row.id, async () => {
        await revokeApproval(row.id, revokeReasons[row.id] ?? "");
        setRevokeReasons((previous) => {
          const next = { ...previous };
          delete next[row.id];
          return next;
        });
        setNotice(`Approval \`${row.tool}\` was revoked; the call will not run.`);
        await load();
      });
    },
    [load, revokeReasons, runBusyAction, setNotice],
  );

  const expire = useCallback(
    async (row: PendingApproval) => {
      await runBusyAction(row.id, async () => {
        await expireApproval(row.id);
        setNotice(`Approval \`${row.tool}\` was marked expired.`);
        await load();
      });
    },
    [load, runBusyAction, setNotice],
  );

  return (
    <div className="space-y-4">
      <ActionPanelShell
        title="Tool approval review"
        description="Each decision is bound to one call and expires. Deciding does not resume the run: resume is the separate, explicit step."
        loading={loading}
        error={error}
        notice={notice}
        onReload={() => void load()}
      >
        {rows.length === 0 && error ? (
          <Notice
            message="The approval list is unavailable; an error is not evidence that no calls are waiting."
            tone="neutral"
          />
        ) : rows.length === 0 ? (
          <EmptyState
            title="No approvals waiting for review or continuation"
            hint="Decided calls remain here until consumed. An unreadable list is reported as unavailable, not empty."
          />
        ) : (
          <ul className="space-y-2">
            {rows.map((row) => (
              <li
                key={row.id}
                data-approval-id={row.id}
                className="space-y-1.5 rounded-xl border border-agent-line-subtle p-2.5 text-xs"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <code className="font-semibold">{row.tool}</code>
                    <Badge tone={row.risk === "read_only" ? "gray" : "amber"}>{row.risk}</Badge>
                    <Badge tone="blue">{row.state}</Badge>
                  </div>
                  <span className="text-xs text-agent-ink-tertiary">
                    expires {when(row.expires_at)}
                  </span>
                </div>
                <p className="text-agent-ink-secondary">{row.reason ?? "Reason not reported"}</p>
                <p className="font-mono text-xs text-agent-ink-secondary">
                  call {row.call_id} · digest {row.argument_digest}
                </p>
                <p className="font-mono text-xs text-agent-ink-secondary">
                  run {row.run_id} · thread {row.thread_id}
                </p>
                <div className="flex flex-wrap items-end gap-2">
                  <Field label="Note (optional)" className="flex-1 min-w-48">
                    <input
                      className={inputCls}
                      value={notes[row.id] ?? ""}
                      onChange={(event) =>
                        setNotes((previous) => ({ ...previous, [row.id]: event.target.value }))
                      }
                    />
                  </Field>
                  <Btn
                    disabled={busy !== null || !canDecideApproval(row)}
                    onClick={() => void decide(row, true, "once")}
                  >
                    Allow once
                  </Btn>
                  <Btn
                    variant="ghost"
                    disabled={busy !== null || !canDecideApproval(row)}
                    onClick={() => void decide(row, true, "session")}
                  >
                    Allow for session
                  </Btn>
                  <Btn
                    variant="danger"
                    disabled={busy !== null || !canDecideApproval(row)}
                    onClick={() => void decide(row, false, "once")}
                  >
                    Deny
                  </Btn>
                  <Btn
                    variant="ghost"
                    disabled={busy !== null || !canResumeApproval(row)}
                    onClick={() => void resume(row)}
                  >
                    Resume run
                  </Btn>
                  {(row.state === "pending" || row.state === "approved") && (
                    <Btn
                      variant="ghost"
                      disabled={busy !== null}
                      onClick={() => void expire(row)}
                      ariaLabel="Expire: mark this approval expired; the server refuses until its recorded expiry has passed"
                    >
                      Expire
                    </Btn>
                  )}
                </div>
                {row.state === "approved" && (
                  <div className="flex flex-wrap items-end gap-2 border-t border-agent-line-subtle pt-2">
                    <Field label="Revocation reason (required)" className="flex-1 min-w-48">
                      <input
                        className={inputCls}
                        value={revokeReasons[row.id] ?? ""}
                        onChange={(event) =>
                          setRevokeReasons((previous) => ({
                            ...previous,
                            [row.id]: event.target.value,
                          }))
                        }
                        placeholder="Why this approved call must not run"
                      />
                    </Field>
                    <Btn
                      variant="danger"
                      disabled={busy !== null || !(revokeReasons[row.id] ?? "").trim()}
                      onClick={() => void revoke(row)}
                    >
                      Revoke
                    </Btn>
                  </div>
                )}
              </li>
            ))}
          </ul>
        )}
      </ActionPanelShell>
    </div>
  );
}

/* ══ Search ════════════════════════════════════════════════════════ */

function SearchPanel() {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResults | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);

  const run = useCallback(async () => {
    if (!query.trim()) {
      setResults(null);
      return;
    }
    setBusy(true);
    try {
      setResults(await searchSessions(query.trim()));
      setError(null);
    } catch (failure) {
      setResults(null);
      setError(errMsg(failure));
    } finally {
      setBusy(false);
    }
  }, [query]);

  const copy = useCallback(async (value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(value);
      window.setTimeout(() => setCopied(null), COPIED_SHORT_MS);
    } catch {
      setError("The browser refused clipboard access; select the id and copy it manually.");
    }
  }, []);

  return (
    <div className="space-y-4">
      <SettingsCard title="Search past conversations">
        <div className="space-y-3 py-3">
          <div className="flex flex-wrap items-end gap-2">
            <Field label="Query" className="flex-1 min-w-60">
              <input
                className={inputCls}
                value={query}
                placeholder="What did I ask about the release process?"
                onChange={(event) => setQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void run();
                }}
              />
            </Field>
            <Btn onClick={() => void run()} disabled={busy}>
              {busy ? "Searching…" : "Search"}
            </Btn>
            {results && (
              <Btn variant="ghost" onClick={() => setResults(null)}>
                Clear
              </Btn>
            )}
          </div>
          {error && <ErrorBox message={error} />}
          {results && (
            <p className="text-xs text-agent-ink-secondary">
              {results.hits.length} message{results.hits.length === 1 ? "" : "s"} across{" "}
              {results.sessions.length} session{results.sessions.length === 1 ? "" : "s"} · searched{" "}
              {results.scanned} rows with {results.strategy}
            </p>
          )}
        </div>
      </SettingsCard>

      {results && (
        <SettingsCard title="Matches">
          <div className="space-y-2 py-3">
            {results.hits.length === 0 ? (
              <p className="text-xs text-agent-ink-secondary">Nothing matched.</p>
            ) : (
              <ul className="space-y-1.5">
                {results.hits.map((hit) => (
                  <li
                    key={hit.message_id}
                    className="rounded-lg border border-agent-line-subtle px-2 py-1.5 text-xs"
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-xs text-agent-ink-tertiary">
                        {when(hit.created_at)} · {hit.role} · score {hit.score.toFixed(2)}
                      </span>
                      <Btn variant="ghost" onClick={() => void copy(hit.thread_id)}>
                        {copied === hit.thread_id ? "Copied" : "Copy thread id"}
                      </Btn>
                    </div>
                    <p className="mt-0.5 whitespace-pre-wrap break-words">
                      {hit.content.slice(0, 400)}
                      {hit.truncated ? " …" : ""}
                    </p>
                    <p className="font-mono text-xs text-agent-ink-secondary">
                      thread {hit.thread_id}
                    </p>
                  </li>
                ))}
              </ul>
            )}
            {results.sessions.length > 0 && (
              <>
                <h4 className="pt-1 text-xs font-semibold">Sessions in this result</h4>
                <ul className="space-y-1">
                  {results.sessions.map((session) => (
                    <li key={session.thread_id} className="text-xs text-agent-ink-secondary">
                      <strong className="text-agent-ink-primary">
                        {session.title ?? session.thread_id}
                      </strong>{" "}
                      · {session.message_count} messages · last {when(session.last_message_at)}
                      {session.demoted ? " · demoted" : ""}
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
        </SettingsCard>
      )}
    </div>
  );
}

/* ══ Learning ══════════════════════════════════════════════════════ */

/** A count the server sent, or the shared marker when the field was omitted. */
function countText(value: number | undefined): string {
  return value === undefined ? NOT_REPORTED : String(value);
}

function LearningPanel() {
  const [graph, setGraph] = useState<LearningGraph | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setGraph(await fetchLearningGraph());
      setError(null);
    } catch (failure) {
      setError(errMsg(failure));
    }
  }, []);

  useInitialLoad(load);

  const stats = graph?.stats ?? {};

  return (
    <div className="space-y-4">
      <SettingsCard
        title="Learning graph"
        description="A node is here only because it carries a real learning signal — a skill that shipped with the project is not something the agent learned."
      >
        <div className="space-y-3 py-3">
          <ReloadRow onClick={() => void load()} label="Reload" />
          <StateBoundary
            loading={!graph && !error}
            skeleton={<SkeletonList rows={2} />}
            error={error}
            onRetry={() => void load()}
          >
            <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
              <StatCard label="nodes" value={countText(stats.nodes)} />
              <StatCard label="edges" value={countText(stats.edges)} />
              <StatCard label="linked" value={countText(stats.linked_nodes)} />
              <StatCard label="agent-created" value={countText(stats.agent_created)} />
              <StatCard label="categories" value={countText(stats.categories)} />
            </div>
          </StateBoundary>
        </div>
      </SettingsCard>

      {graph && (
        <>
          <DataTablePage
            caption="Nodes"
            columns={[
              {
                id: "kind",
                header: "Kind",
                cell: (node) => <Badge tone="blue">{node.kind}</Badge>,
              },
              { id: "label", header: "Label", cell: (node) => node.label },
              {
                id: "category",
                header: "Category",
                cell: (node) => node.category,
                className: "text-agent-ink-secondary",
              },
              {
                id: "uses",
                header: "Uses",
                cell: (node) => <span className="font-mono">{node.use_count}</span>,
              },
            ]}
            rows={graph.nodes}
            rowKey={(node) => node.id}
            empty={
              <p>
                Nothing learned yet. The agent writes here once it has created a skill or a memory.
              </p>
            }
          />
          {graph.edges.length > 0 && (
            <DataTablePage
              caption="Links"
              columns={[
                {
                  id: "from",
                  header: "From",
                  cell: (edge) => <span className="font-mono">{edge.from}</span>,
                },
                {
                  id: "to",
                  header: "To",
                  cell: (edge) => <span className="font-mono">{edge.to}</span>,
                },
                { id: "relation", header: "Relation", cell: (edge) => edge.relation },
                {
                  id: "weight",
                  header: "Weight",
                  cell: (edge) => <span className="font-mono">{edge.weight}</span>,
                },
              ]}
              rows={graph.edges}
              rowKey={(edge) => `${edge.from}-${edge.to}-${edge.relation}-${edge.weight}`}
              empty={<p>No links between learned nodes.</p>}
            />
          )}
        </>
      )}
    </div>
  );
}

/* ══ Recovery ══════════════════════════════════════════════════════ */

function RecoveryPanel() {
  const { rows: runs, error, setError, loading, load } = useListLoad(fetchRecoveryRuns);
  const { notice, setNotice, busy, runBusyAction } = useBusyAction(setError);

  const resume = useCallback(
    async (run: RecoveryRun) => {
      await runBusyAction(run.id, async () => {
        await resumeRun(run.id);
        setNotice(
          `Resume requested for run ${run.id}. The run's own lifecycle decides the outcome.`,
        );
        await load();
      });
    },
    [load, runBusyAction, setNotice],
  );

  return (
    <div className="space-y-4">
      <ActionPanelShell
        title="Interrupted run recovery"
        description="A resume records the operator's intent; the run's own lifecycle still decides its terminal state."
        loading={loading}
        error={error}
        notice={notice}
        onReload={() => void load()}
      >
        {runs.length === 0 ? (
          <EmptyState
            title="No active runs need recovery"
            hint="Runs appear here only while they are non-terminal and were left behind by an earlier process."
          />
        ) : (
          <ul className="divide-y divide-agent-line-subtle">
            {runs.map((run) => (
              <li key={run.id}>
                <SettingsRow
                  label={run.id}
                  description={`${run.latest_event?.kind ?? "no journal event"} · ${run.latest_event?.message ?? run.error ?? "No interruption detail"}`}
                >
                  <div className="flex items-center gap-2">
                    <Badge tone="amber">{run.state}</Badge>
                    <Btn disabled={busy !== null} onClick={() => void resume(run)}>
                      {busy === run.id ? "Resuming…" : "Resume"}
                    </Btn>
                  </div>
                </SettingsRow>
              </li>
            ))}
          </ul>
        )}
      </ActionPanelShell>
    </div>
  );
}

/* ══ Page shell ════════════════════════════════════════════════════ */

export function UtilitiesSection() {
  const [panel, setPanel] = useState<Panel>(() =>
    typeof window !== "undefined" && new URLSearchParams(window.location.search).has("approval")
      ? "approvals"
      : "tools",
  );

  /** Narrow a `PageTabs` selection back to this page's own panel union. */
  const selectPanel = (id: string) => {
    const next = PANELS.find((entry) => entry.id === id);
    if (next) setPanel(next.id);
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Utilities"
          description="Operator diagnostics the workspace keeps: the tool catalogue, search over past conversations, the learning graph and interrupted-run recovery."
          tabs={
            <PageTabs
              aria-label="Utility panels"
              items={PANELS.map((entry) => ({ id: entry.id, label: entry.label }))}
              value={panel}
              onChange={selectPanel}
            />
          }
        />

        <UtilitiesPanel id="tools" active={panel === "tools"}>
          <ToolsPanel />
        </UtilitiesPanel>
        <UtilitiesPanel id="approvals" active={panel === "approvals"}>
          <ApprovalsPanel />
        </UtilitiesPanel>
        <UtilitiesPanel id="search" active={panel === "search"}>
          <SearchPanel />
        </UtilitiesPanel>
        <UtilitiesPanel id="learning" active={panel === "learning"}>
          <LearningPanel />
        </UtilitiesPanel>
        <UtilitiesPanel id="recovery" active={panel === "recovery"}>
          <RecoveryPanel />
        </UtilitiesPanel>
      </div>
    </div>
  );
}
