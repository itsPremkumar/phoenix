"use client";

import React, { useCallback, useEffect, useState } from "react";
import { stampOr } from "@/lib/time";
import {
  Section,
  StatCard,
  EmptyState,
  ErrorBox,
  Notice,
  SkeletonList,
  Btn,
  Field,
  Badge,
  inputCls,
} from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  type LearningGraph,
  type PendingApproval,
  type RecoveryRun,
  type SearchResults,
  type ToolSpec,
  type Toolset,
  type VisibleTools,
  decideApproval,
  canDecideApproval,
  canResumeApproval,
  expireApproval,
  fetchApprovalReview,
  fetchLearningGraph,
  fetchRecoveryRuns,
  fetchTools,
  fetchToolsets,
  fetchVisibleTools,
  resumeApproval,
  resumeRun,
  revokeApproval,
  searchSessions,
} from "@/lib/utilities";

/**
 * The utility surfaces: tool catalogue, cross-session search, the learning graph
 * and interrupted-run recovery.
 *
 * These four lived only in the retired `apps/web` console. They share a view
 * because they are read-mostly operator diagnostics rather than primary work
 * surfaces, and because four more top-level tabs would have buried the nav.
 *
 * Each panel owns its own load and its own error: a dead recovery endpoint must
 * not make the tool catalogue look empty.
 */

type Panel = "tools" | "approvals" | "search" | "learning" | "recovery";

const PANELS: { id: Panel; label: string; blurb: string }[] = [
  { id: "tools", label: "Tools", blurb: "Toolset groups, the tool catalogue and what the model can see" },
  { id: "approvals", label: "Approvals", blurb: "Pending tool calls: decide the exact call, then resume the run" },
  { id: "search", label: "Search", blurb: "Search past conversations and jump back to the message" },
  { id: "learning", label: "Learning", blurb: "What the agent has learned: skills, memories and their links" },
  { id: "recovery", label: "Recovery", blurb: "Runs interrupted mid-flight, with an explicit resume" },
];

function when(value: string | null | undefined): string {
  if (!value) return "not reported";
  return stampOr(value, "raw") ?? value;
}

function ToolsPanel() {
  const [tools, setTools] = useState<ToolSpec[]>([]);
  const [toolsets, setToolsets] = useState<{ known: Toolset[]; active: Toolset[] }>({
    known: [],
    active: [],
  });
  const [visible, setVisible] = useState<VisibleTools | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [catalogue, groups, view] = await Promise.all([
        fetchTools(),
        fetchToolsets(),
        fetchVisibleTools(),
      ]);
      setTools(catalogue);
      setToolsets(groups);
      setVisible(view);
      setError(null);
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const visibility = (name: string) => {
    if (!visible) return "not reported";
    if (visible.visible.includes(name)) return "visible";
    if (visible.deferred.includes(name)) return "behind the bridge";
    return "hidden";
  };

  return (
    <div className="space-y-3">
      {error && <ErrorBox message={error} onRetry={() => void load()} />}

      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h3 className="text-sm font-semibold">Toolsets</h3>
          <Btn variant="ghost" onClick={() => void load()} disabled={loading}>
            Reload
          </Btn>
        </div>
        {toolsets.known.length === 0 ? (
          <p className="text-xs text-muted-foreground">No toolsets are defined.</p>
        ) : (
          <ul className="space-y-1">
            {toolsets.known.map((group) => {
              const active = toolsets.active.find((entry) => entry.name === group.name);
              return (
                <li
                  key={group.name}
                  className="rounded-lg border border-border/50 px-2 py-1.5 text-xs space-y-0.5"
                >
                  <div className="flex items-center gap-2 flex-wrap">
                    <Badge tone={group.enabled ? "green" : "gray"}>
                      {group.enabled ? "enabled" : "disabled"}
                    </Badge>
                    <strong>{group.name}</strong>
                    <span className="text-muted-foreground">
                      {active?.tools ? `${active.tools.length} tools` : "no active summary"}
                    </span>
                  </div>
                  {group.description && (
                    <p className="text-muted-foreground">{group.description}</p>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>

      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">Tool catalogue</h3>
          <p className="text-[11px] text-muted-foreground">
            {tools.length} registered · {visible?.visible.length ?? 0} visible to the model · tool
            search <code>{visible?.tool_search ?? "not reported"}</code>
            {visible && visible.deferred.length > 0
              ? ` · ${visible.deferred.length} behind the bridge`
              : ""}
          </p>
        </div>
        {loading ? (
          <SkeletonList rows={4} />
        ) : tools.length === 0 ? (
          <EmptyState
            title="No tools are registered"
            hint="An empty catalogue means the runtime listed no tool specs — a failure to read them is reported above instead."
          />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-xs">
              <thead className="text-left text-muted-foreground">
                <tr>
                  <th className="py-1 pr-3">Tool</th>
                  <th className="py-1 pr-3">Risk</th>
                  <th className="py-1 pr-3">Description</th>
                  <th className="py-1">Model</th>
                </tr>
              </thead>
              <tbody>
                {tools.map((tool) => (
                  <tr key={tool.name} className="border-t border-border/40 align-top">
                    <td className="py-1 pr-3 font-mono">{tool.name}</td>
                    <td className="py-1 pr-3">
                      <Badge tone={tool.risk === "read_only" ? "gray" : "amber"}>{tool.risk}</Badge>
                    </td>
                    <td className="py-1 pr-3 text-muted-foreground">{tool.description}</td>
                    <td className="py-1">{visibility(tool.name)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </div>
  );
}

function ApprovalsPanel() {
  const [rows, setRows] = useState<PendingApproval[]>([]);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  /** Revoke reasons, keyed by approval id; revoke is refused without one. */
  const [revokeReasons, setRevokeReasons] = useState<Record<string, string>>({});

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setRows(await fetchApprovalReview());
      setError(null);
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const decide = useCallback(
    async (row: PendingApproval, allow: boolean, scope: "once" | "session") => {
      setBusy(row.id);
      setError(null);
      try {
        const decided = await decideApproval(row.id, allow, scope, notes[row.id]);
        setRows((previous) => previous.map((entry) => entry.id === decided.id ? decided : entry));
        setNotice(
          allow
            ? `Decision saved for \`${row.tool}\` ${scope === "session" ? "with a session grant on resume" : "for this call"}. No tool has run yet; resume is a separate step.`
            : `Denial saved for \`${row.tool}\`. Resume will report the refusal without executing the denied call.`,
        );
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load, notes],
  );

  const resume = useCallback(
    async (row: PendingApproval) => {
      setBusy(row.id);
      setError(null);
      try {
        const resumed = await resumeApproval(row.id);
        if (resumed.run_id !== row.run_id || resumed.thread_id !== row.thread_id) {
          throw new Error("The runtime returned continuation for a different run. Refresh before retrying.");
        }
        setNotice(`The runtime completed continuation for \`${row.tool}\`. Inspect the run for its authoritative result.`);
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  const revoke = useCallback(
    async (row: PendingApproval) => {
      setBusy(row.id);
      setError(null);
      try {
        await revokeApproval(row.id, revokeReasons[row.id] ?? "");
        setRevokeReasons((previous) => {
          const next = { ...previous };
          delete next[row.id];
          return next;
        });
        setNotice(`Approval \`${row.tool}\` was revoked; the call will not run.`);
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load, revokeReasons],
  );

  const expire = useCallback(
    async (row: PendingApproval) => {
      setBusy(row.id);
      setError(null);
      try {
        await expireApproval(row.id);
        setNotice(`Approval \`${row.tool}\` was marked expired.`);
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  return (
    <div className="space-y-3">
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div>
            <h3 className="text-sm font-semibold">Tool approval review</h3>
            <p className="text-[11px] text-muted-foreground">
              Each decision is bound to one call and expires. Deciding does not resume the run:
              resume is the separate, explicit step.
            </p>
          </div>
          <Btn variant="ghost" onClick={() => void load()} disabled={loading}>
            Refresh
          </Btn>
        </div>
        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {notice && <Notice message={notice} tone="neutral" />}
        {loading ? (
          <SkeletonList rows={2} />
        ) : rows.length === 0 && error ? (
          <Notice message="The approval list is unavailable; an error is not evidence that no calls are waiting." tone="neutral" />
        ) : rows.length === 0 ? (
          <EmptyState
            title="No approvals waiting for review or continuation"
            hint="Decided calls remain here until consumed. An unreadable list is reported as unavailable, not empty."
          />
        ) : (
          <ul className="space-y-2">
            {rows.map((row) => (
              <li key={row.id} data-approval-id={row.id} className="rounded-xl border border-border/60 p-2.5 space-y-1.5 text-xs">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex items-center gap-2 flex-wrap">
                    <code className="font-semibold">{row.tool}</code>
                    <Badge tone={row.risk === "read_only" ? "gray" : "amber"}>{row.risk}</Badge>
                    <Badge tone="blue">{row.state}</Badge>
                  </div>
                  <span className="text-[11px] text-muted-foreground">
                    expires {when(row.expires_at)}
                  </span>
                </div>
                <p className="text-muted-foreground">{row.reason ?? "Reason not reported"}</p>
                <p className="font-mono text-[10px] text-muted-foreground">
                  call {row.call_id} · digest {row.argument_digest}
                </p>
                <p className="font-mono text-[10px] text-muted-foreground">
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
                  <Btn disabled={busy !== null || !canDecideApproval(row)} onClick={() => void decide(row, true, "once")}>
                    Allow once
                  </Btn>
                  <Btn
                    variant="ghost"
                    disabled={busy !== null || !canDecideApproval(row)}
                    onClick={() => void decide(row, true, "session")}
                  >
                    Allow for session
                  </Btn>
                  <Btn variant="danger" disabled={busy !== null || !canDecideApproval(row)} onClick={() => void decide(row, false, "once")}>
                    Deny
                  </Btn>
                  <Btn variant="ghost" disabled={busy !== null || !canResumeApproval(row)} onClick={() => void resume(row)}>
                    Resume run
                  </Btn>
                  {(row.state === "pending" || row.state === "approved") && (
                    <Btn
                      variant="ghost"
                      disabled={busy !== null}
                      onClick={() => void expire(row)}
                      title="Mark this approval expired; the server refuses until its recorded expiry has passed"
                    >
                      Expire
                    </Btn>
                  )}
                </div>
                {row.state === "approved" && (
                  <div className="flex flex-wrap items-end gap-2 border-t border-border/40 pt-1.5">
                    <Field label="Revocation reason (required)" className="flex-1 min-w-48">
                      <input
                        className={inputCls}
                        value={revokeReasons[row.id] ?? ""}
                        onChange={(event) =>
                          setRevokeReasons((previous) => ({ ...previous, [row.id]: event.target.value }))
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
      </div>
    </div>
  );
}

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
      window.setTimeout(() => setCopied(null), 1500);
    } catch {
      setError("The browser refused clipboard access; select the id and copy it manually.");
    }
  }, []);

  return (
    <div className="space-y-3">
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <h3 className="text-sm font-semibold">Search past conversations</h3>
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
          <p className="text-[11px] text-muted-foreground">
            {results.hits.length} message{results.hits.length === 1 ? "" : "s"} across{" "}
            {results.sessions.length} session{results.sessions.length === 1 ? "" : "s"} · searched{" "}
            {results.scanned} rows with {results.strategy}
          </p>
        )}
      </div>

      {results && (
        <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
          <h3 className="text-sm font-semibold">Matches</h3>
          {results.hits.length === 0 ? (
            <p className="text-xs text-muted-foreground">Nothing matched.</p>
          ) : (
            <ul className="space-y-1.5">
              {results.hits.map((hit) => (
                <li key={hit.message_id} className="rounded-lg border border-border/50 px-2 py-1.5 text-xs">
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <span className="text-[11px] text-muted-foreground">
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
                  <p className="font-mono text-[10px] text-muted-foreground">thread {hit.thread_id}</p>
                </li>
              ))}
            </ul>
          )}
          {results.sessions.length > 0 && (
            <>
              <h4 className="text-xs font-semibold pt-1">Sessions in this result</h4>
              <ul className="space-y-1">
                {results.sessions.map((session) => (
                  <li key={session.thread_id} className="text-[11px] text-muted-foreground">
                    <strong className="text-foreground">{session.title ?? session.thread_id}</strong> ·{" "}
                    {session.message_count} messages · last {when(session.last_message_at)}
                    {session.demoted ? " · demoted" : ""}
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}
    </div>
  );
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

  useEffect(() => {
    void load();
  }, [load]);

  const stats = graph?.stats ?? {};

  return (
    <div className="space-y-3">
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h3 className="text-sm font-semibold">Learning graph</h3>
          <Btn variant="ghost" onClick={() => void load()}>
            Reload
          </Btn>
        </div>
        <p className="text-[11px] text-muted-foreground">
          A node is here only because it carries a real learning signal — a skill that shipped with
          the project is not something the agent learned.
        </p>
        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {!graph && !error ? (
          <SkeletonList rows={2} />
        ) : (
          <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
            <StatCard label="nodes" value={String(stats.nodes ?? 0)} />
            <StatCard label="edges" value={String(stats.edges ?? 0)} />
            <StatCard label="linked" value={String(stats.linked_nodes ?? 0)} />
            <StatCard label="agent-created" value={String(stats.agent_created ?? 0)} />
            <StatCard label="categories" value={String(stats.categories ?? 0)} />
          </div>
        )}
      </div>

      {graph && (
        <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
          <h3 className="text-sm font-semibold">Nodes</h3>
          {graph.nodes.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border/70 px-4 py-6 text-center">
              <p className="text-xs text-muted-foreground">
                Nothing learned yet. The agent writes here once it has created a skill or a memory.
              </p>
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-xs">
                <thead className="text-left text-muted-foreground">
                  <tr>
                    <th className="py-1 pr-3">Kind</th>
                    <th className="py-1 pr-3">Label</th>
                    <th className="py-1 pr-3">Category</th>
                    <th className="py-1">Uses</th>
                  </tr>
                </thead>
                <tbody>
                  {graph.nodes.map((node) => (
                    <tr key={node.id} className="border-t border-border/40">
                      <td className="py-1 pr-3">
                        <Badge tone="blue">{node.kind}</Badge>
                      </td>
                      <td className="py-1 pr-3">{node.label}</td>
                      <td className="py-1 pr-3 text-muted-foreground">{node.category}</td>
                      <td className="py-1 font-mono">{node.use_count}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {graph.edges.length > 0 && (
            <>
              <h4 className="text-xs font-semibold pt-1">Links</h4>
              <div className="overflow-x-auto">
                <table className="w-full text-xs">
                  <thead className="text-left text-muted-foreground">
                    <tr>
                      <th className="py-1 pr-3">From</th>
                      <th className="py-1 pr-3">To</th>
                      <th className="py-1 pr-3">Relation</th>
                      <th className="py-1">Weight</th>
                    </tr>
                  </thead>
                  <tbody>
                    {graph.edges.map((edge, index) => (
                      <tr key={`${edge.from}-${edge.to}-${index}`} className="border-t border-border/40">
                        <td className="py-1 pr-3 font-mono">{edge.from}</td>
                        <td className="py-1 pr-3 font-mono">{edge.to}</td>
                        <td className="py-1 pr-3">{edge.relation}</td>
                        <td className="py-1 font-mono">{edge.weight}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}

function RecoveryPanel() {
  const [runs, setRuns] = useState<RecoveryRun[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setRuns(await fetchRecoveryRuns());
      setError(null);
    } catch (failure) {
      setError(errMsg(failure));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const resume = useCallback(
    async (run: RecoveryRun) => {
      setBusy(run.id);
      setError(null);
      try {
        await resumeRun(run.id);
        setNotice(`Resume requested for run ${run.id}. The run's own lifecycle decides the outcome.`);
        await load();
      } catch (failure) {
        setError(errMsg(failure));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  return (
    <div className="space-y-3">
      <div className="rounded-2xl border border-border/60 bg-card p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div>
            <h3 className="text-sm font-semibold">Interrupted run recovery</h3>
            <p className="text-[11px] text-muted-foreground">
              A resume records the operator's intent; the run's own lifecycle still decides its
              terminal state.
            </p>
          </div>
          <Btn variant="ghost" onClick={() => void load()} disabled={loading}>
            Refresh
          </Btn>
        </div>
        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {notice && <Notice message={notice} tone="neutral" />}
        {loading ? (
          <SkeletonList rows={2} />
        ) : runs.length === 0 ? (
          <EmptyState
            title="No active runs need recovery"
            hint="Runs appear here only while they are non-terminal and were left behind by an earlier process."
          />
        ) : (
          <ul className="space-y-1.5">
            {runs.map((run) => (
              <li key={run.id} className="rounded-lg border border-border/50 px-2 py-1.5 text-xs">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <Badge tone="amber">{run.state}</Badge>
                      <code className="text-[11px]">{run.id}</code>
                    </div>
                    <p className="text-[11px] text-muted-foreground mt-0.5">
                      {run.latest_event?.kind ?? "no journal event"} ·{" "}
                      {run.latest_event?.message ?? run.error ?? "No interruption detail"}
                    </p>
                  </div>
                  <Btn disabled={busy !== null} onClick={() => void resume(run)}>
                    {busy === run.id ? "Resuming…" : "Resume"}
                  </Btn>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

export function UtilitiesSection() {
  const [panel, setPanel] = useState<Panel>(() => typeof window !== "undefined"
    && new URLSearchParams(window.location.search).has("approval") ? "approvals" : "tools");

  return (
    <Section
      title="Utilities"
      hint="Operator diagnostics the workspace keeps: the tool catalogue, search over past conversations, the learning graph and interrupted-run recovery."
      actions={
        <div className="flex items-center gap-1 flex-wrap" role="tablist" aria-label="Utility panels">
          {PANELS.map((entry) => (
            <Btn
              key={entry.id}
              variant={panel === entry.id ? "primary" : "ghost"}
              onClick={() => setPanel(entry.id)}
              title={entry.blurb}
              ariaCurrent={panel === entry.id}
            >
              {entry.label}
            </Btn>
          ))}
        </div>
      }
    >
      {panel === "tools" && <ToolsPanel />}
      {panel === "approvals" && <ApprovalsPanel />}
      {panel === "search" && <SearchPanel />}
      {panel === "learning" && <LearningPanel />}
      {panel === "recovery" && <RecoveryPanel />}
    </Section>
  );
}
