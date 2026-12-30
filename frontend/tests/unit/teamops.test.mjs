// TeamOps swarm client contract tests: owner-visible reads reject on failure,
// and mutations use the server's goal/lease vocabulary rather than stale aliases.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();
const source = readFileSync(new URL("../../src/lib/teamops.ts", import.meta.url), "utf8");
const teamops = await import(
  moduleUrl("teamops", {
    stubs: {
      "./http": stubUrl,
      "./api-envelope": moduleUrl("api-envelope"),
      "./group-rooms": moduleUrl("group-rooms", { stubs: { "./http": stubUrl } }),
    },
  })
);
const { setHttpHandler } = await import(stubUrl);

test("only non-terminal, non-paused swarms need live refresh", () => {
  assert.equal(teamops.hasRefreshableSwarms([]), false);
  assert.equal(
    teamops.hasRefreshableSwarms([{ status: "completed" }, { status: "failed" }]),
    false,
  );
  assert.equal(teamops.hasRefreshableSwarms([{ status: "paused" }]), false);
  assert.equal(teamops.hasRefreshableSwarms([{ status: "running" }]), true);
  assert.equal(teamops.hasRefreshableSwarms([{ status: "partial_success" }]), true);
  assert.equal(teamops.hasRefreshableSwarms([{ status: "future_gateway_state" }]), true);
});

test("listSwarms surfaces request failures instead of fabricating an empty list", async () => {
  setHttpHandler(() => {
    throw new Error("gateway unavailable");
  });
  await assert.rejects(() => teamops.listSwarms(), /gateway unavailable/);
});

test("createSwarm sends goal and explicit execution-neutral options", async () => {
  const expectedProjection = {
    projected_tasks: 2,
    projected_wall_seconds: 12.5,
    projected_serial_seconds: 20,
    estimated_speedup: 1.6,
    wall_budget_seconds: null,
    wall_budget_exceeded: null,
    tool_budget_calls: null,
    projected_tokens: null,
    projected_tool_calls: null,
    max_concurrency: 4,
    estimate_method: "critical_path_v1",
    basis: "decomposer estimate",
  };
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/swarms");
    assert.equal(method, "POST");
    assert.deepEqual(payload, {
      goal: "Audit services",
      mode: "auto",
      max_concurrency: 4,
      items: undefined,
      budget: undefined,
    });
    return { cost_projection: expectedProjection };
  });
  assert.deepEqual(await teamops.createSwarm("Audit services"), expectedProjection);
});

test("createSwarm keeps an absent projection distinct from a measured zero", async () => {
  setHttpHandler(() => ({ swarm_id: "s1" }));
  assert.equal(await teamops.createSwarm("Audit services"), null);
});

test("createSwarm sends the selected topology and worker concurrency", async () => {
  setHttpHandler((_path, _method, payload) => {
    assert.equal(payload.mode, "map_reduce");
    assert.equal(payload.max_concurrency, 1000);
    assert.equal(payload.items.length, 1000);
    assert.deepEqual(payload.budget, { max_tasks: 1001 });
  });
  await teamops.createSwarm("Process a document collection", {
    mode: "map_reduce",
    maxConcurrency: 1000,
    items: Array.from({ length: 1000 }, (_, index) => `item-${index + 1}`),
    maxTasks: 1001,
  });
});

test("Team Ops presents every Gateway swarm topology and a safe selectable capacity", () => {
  const component = readFileSync(
    new URL("../../src/components/teamops/swarms-panel.tsx", import.meta.url),
    "utf8",
  );
  for (const mode of [
    "auto",
    "parallel",
    "map_reduce",
    "scatter_gather",
    "hierarchical",
    "debate",
    "ensemble",
    "coding_worktree",
    "read_fanout",
    "critical_path_split",
  ]) {
    assert.match(component, new RegExp(`\\["${mode}",`));
  }
  assert.match(component, /value=\{swarmConcurrency\}/);
  assert.match(component, /maxConcurrency: swarmConcurrency/);
  assert.match(component, /type="number"\s+min=\{1\}\s+max=\{16\}/);
  assert.match(component, /up to 1,000/);
  assert.match(component, /task graph width,\s+runtime\/provider limits and budget/);
  assert.match(
    component,
    /model evidenced\s*\{\s*" "\s*\}\s*\{t\.usedModels\.length > 0 \? t\.usedModels\.join/,
  );
  assert.match(component, /Pre-run estimate/);
  assert.match(
    component,
    /Tokens \{lastSwarmProjection\.projection\.projected_tokens \?\? "not estimated"\}/,
  );
});

test("swarm actions and message helpers use encoded swarm ids and bounded routes", async () => {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    if (path.endsWith("/messages") && method === "GET") return { data: [] };
    if (path.endsWith("/messages")) return { data: { id: "m1", from_bot: "b1", content: "note" } };
    return undefined;
  });
  await teamops.swarmAction("swm/a", "run-async");
  // A second argument must never reach the wire: `swarm_messages` parses only
  // `limit`, so topic/task_id/since_sequence were silently ignored and the
  // unfiltered window was rendered as if it had been filtered.
  await teamops.swarmMessages("swm/a", "results");
  await teamops.swarmMessages("swm/a", {
    topic: "status",
    taskId: "task-1",
    sinceSequence: 7,
    limit: 256,
  });
  const posted = await teamops.publishSwarmMessage("swm/a", {
    from: "b1",
    content: "note",
    topic: "results",
  });
  assert.deepEqual(
    calls.map((call) => [call.method, call.path]),
    [
      ["POST", "/swarms/swm%2Fa/run-async"],
      ["GET", "/swarms/swm%2Fa/messages"],
      ["GET", "/swarms/swm%2Fa/messages"],
      ["POST", "/swarms/swm%2Fa/messages"],
    ],
  );
  // `SwarmMessageRequest` reads `from` + `message` and denies unknown fields;
  // the old {topic, sender, kind, content, task_id} body never deserialized.
  assert.deepEqual(calls[3].payload, { from: "b1", message: "note", topic: "results" });
  assert.equal(posted.id, "m1");
  assert.equal(posted.fromBot, "b1");
});

test("the blackboard client carries no filter the server does not implement", () => {
  // The route parses only `limit`; a filter the server ignores makes the
  // returned window look filtered when it is not.
  for (const token of [
    "SwarmMessageQuery",
    "swarmMessageQuery",
    'params.set("topic"',
    'params.set("task_id"',
    'params.set("since_sequence"',
  ]) {
    assert.ok(!source.includes(token), `${token} must be gone from teamops.ts`);
  }
});

test("the blackboard window copy states the server's real default and ceiling", () => {
  const workforce = readFileSync(
    new URL(
      "../../../crates/hosts/phoenix-api-company-workforce/src/workforce.rs",
      import.meta.url,
    ),
    "utf8",
  );
  const serverDefault = workforce.match(/SWARM_MESSAGES_DEFAULT_LIMIT: usize = (\d+)/);
  const serverMax = workforce.match(/MAX_QUERY_LIMIT: usize = (\d+)/);
  assert.ok(serverDefault, "workforce.rs must name the blackboard default window");
  assert.ok(serverMax, "workforce.rs must name the query ceiling");
  assert.equal(
    teamops.SWARM_MESSAGE_WINDOW,
    Number(serverDefault[1]),
    "the client copy must state the server's default window",
  );
  assert.ok(
    teamops.SWARM_MESSAGE_WINDOW <= Number(serverMax[1]),
    "the default window can never exceed the server's clamp",
  );
  assert.match(
    workforce,
    /resolved_limit\(query\.limit, SWARM_MESSAGES_DEFAULT_LIMIT\)/,
    "the route must read the named default, not a second literal",
  );
  const component = readFileSync(
    new URL("../../src/components/teamops/swarms-panel.tsx", import.meta.url),
    "utf8",
  );
  assert.match(component, /newest \{SWARM_MESSAGE_WINDOW\} messages/);
  assert.doesNotMatch(component, /newest 50/);
});

// UX6-5 regression guard (source pin, not a render proof): an effect whose
// dependency is a bare function identifier recreated on every render loops
// forever - the effect runs, sets state, re-renders, and the dependency is new
// again. `[load]` on an unmemoized `load` did exactly that (React: "Maximum
// update depth exceeded"). A loader is only a legal dependency when it is
// wrapped in useCallback, so no `const X = async (` identifier may appear in
// any dependency array, and the dependency must never be silenced.
test("effect dependencies are stable inputs, never an unmemoized loader", () => {
  const component = [
    "../../src/components/sections/TeamOpsSection.tsx",
    "../../src/components/teamops/worker-fleet-panel.tsx",
    "../../src/components/teamops/company-panel.tsx",
    "../../src/components/teamops/inbox-panel.tsx",
    "../../src/components/teamops/swarms-panel.tsx",
    "../../src/components/teamops/groups-panel.tsx",
  ]
    .map((path) => readFileSync(new URL(path, import.meta.url), "utf8"))
    .join("\n");
  const unmemoized = new Set([...component.matchAll(/const (\w+) = async \(/g)].map((m) => m[1]));
  for (const [, deps] of component.matchAll(/\}, \[([^\]]+)\]\);/g)) {
    for (const dep of deps.split(",").map((d) => d.trim())) {
      assert.ok(
        !unmemoized.has(dep),
        `${dep} is recreated on every render and cannot be an effect dependency`,
      );
    }
  }
  assert.doesNotMatch(
    component,
    /eslint-disable-next-line react-hooks\/exhaustive-deps/,
    "a dependency is fixed at the cause, never silenced",
  );
});

test("blackboard rows map the route's real fields, not the old invented ones", async () => {
  setHttpHandler(() => ({
    data: [
      {
        id: "msg-1",
        swarm_id: "swm-1",
        topic: "general",
        from_bot: "architect",
        to_bot: "coder",
        kind: "message",
        content: "please review",
        payload: { n: 1 },
        correlation_id: "corr-1",
        status: "unread",
        read_at: null,
        acked_at: null,
        created_at: "2026-10-01T09:00:00+00:00",
      },
    ],
  }));
  const [row] = await teamops.swarmMessages("swm-1");
  assert.deepEqual(row, {
    id: "msg-1",
    swarmId: "swm-1",
    topic: "general",
    fromBot: "architect",
    toBot: "coder",
    kind: "message",
    content: "please review",
    correlationId: "corr-1",
    status: "unread",
    readAt: null,
    ackedAt: null,
    createdAt: "2026-10-01T09:00:00+00:00",
  });
  // The keys the section used to read do not exist on the row: they must be
  // absent, never rendered as the literal "#undefined".
  assert.equal(row.message_id, undefined);
  assert.equal(row.sender, undefined);
  assert.equal(row.sequence, undefined);
});

test("swarmLeader reads the leader route that actually answers", async () => {
  const calls = [];
  setHttpHandler((path, method) => {
    calls.push({ path, method });
    return { swarm_id: "swm/1", leader: "architect" };
  });
  const leader = await teamops.swarmLeader("swm/1");
  assert.deepEqual(calls, [{ path: "/swarms/swm%2F1/leader", method: "GET" }]);
  assert.deepEqual(leader, { swarmId: "swm/1", leader: "architect" });
  setHttpHandler(() => ({ swarm_id: "swm-1", leader: null }));
  assert.deepEqual(await teamops.swarmLeader("swm-1"), { swarmId: "swm-1", leader: null });
});

test("listJobs reads metadata.title and tones every terminal state", async () => {
  setHttpHandler(() => [
    {
      job_id: "job-1",
      status: "failed",
      exit_code: 1,
      error: "executable not found",
      metadata: { title: "Reindex the store", priority: "normal", tags: [] },
    },
  ]);
  const [job] = await teamops.listJobs();
  assert.equal(job.id, "job-1");
  assert.equal(
    job.title,
    "Reindex the store",
    "the server has no kind; its display name is metadata.title",
  );
  assert.equal(job.status, "failed");
  assert.equal(job.error, "executable not found");
  assert.equal(teamops.jobStatusTone("failed"), "red");
  assert.equal(teamops.jobStatusTone("timed_out"), "amber");
  assert.notEqual(teamops.jobStatusTone("failed"), teamops.jobStatusTone("queued"));
  assert.equal(teamops.jobStatusTone("running"), "blue");
  assert.equal(teamops.jobStatusTone("completed"), "green");

  setHttpHandler(() => [{ job_id: "job-2", status: "queued", metadata: {} }]);
  const [untitled] = await teamops.listJobs();
  assert.equal(untitled.title, "Background job", "the server's own default, never a blank line");
});

// Every lifecycle verb must land on a route segment the Gateway really mounts.
// The router mounts "/run-async" (kebab) in
// backend/app/gateway/routers/swarms.py, so the earlier "run_async" spelling
// 404'd at routing and the Run button could never work. Pin all of them, not
// just the one that was wrong, so a future rename cannot pass unnoticed.
test("every swarm lifecycle verb addresses a mounted /swarms/{id}/<verb> route", async () => {
  const calls = [];
  setHttpHandler((path, method) => {
    calls.push({ path, method });
    return undefined;
  });
  assert.deepEqual([...teamops.SWARM_ACTIONS], ["pause", "resume", "cancel", "step", "run-async"]);
  for (const action of teamops.SWARM_ACTIONS) {
    await teamops.swarmAction("swm-1", action);
  }
  assert.deepEqual(
    calls.map((c) => [c.method, c.path]),
    [
      ["POST", "/swarms/swm-1/pause"],
      ["POST", "/swarms/swm-1/resume"],
      ["POST", "/swarms/swm-1/cancel"],
      ["POST", "/swarms/swm-1/step"],
      ["POST", "/swarms/swm-1/run-async"],
    ],
  );
});

// Guard the specific regression: the client must not reintroduce an underscore
// spelling for the background-run verb, which is not a mounted route. Only
// executable lines are inspected, so the rationale in the doc comment (which
// has to name the wrong spelling to explain it) does not trip the guard.
test("the swarm client does not reintroduce the unmounted run_async spelling", () => {
  const codeOnly = source
    .split("\n")
    .filter((line) => !/^\s*(\/\/|\/\*|\*)/.test(line))
    .join("\n");
  assert.ok(
    !/run_async/.test(codeOnly),
    "lib/teamops.ts code must not use run_async; the router mounts run-async",
  );
  assert.ok(
    codeOnly.includes("run-async"),
    "lib/teamops.ts must use the mounted run-async route segment",
  );
});

// ── Group rooms (2.6 mention composer) ─────────────────────────────────────

test("postGroupMessage names the operator as the sender the route requires", async () => {
  // The route 422s on a missing sender, and the orchestration grammar reads
  // sender == "user" as the human — any other name makes the room read the
  // operator as a bot.
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    return undefined;
  });
  await teamops.postGroupMessage("alpha", "@coder status?");
  assert.deepEqual(calls, [
    {
      path: "/groups/alpha/messages",
      method: "POST",
      payload: { message: "@coder status?", sender: "user" },
    },
  ]);
});

test("fetchGroupRoster reads the roster the grammar resolves against", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/groups/alpha/roster");
    assert.equal(method, "GET");
    return {
      room: "alpha",
      direct: ["coder"],
      inherited: ["reviewer"],
      effective: ["coder", "reviewer"],
      direct_count: 1,
      effective_count: 2,
    };
  });
  const roster = await teamops.fetchGroupRoster("alpha");
  assert.equal(roster.room, "alpha");
  assert.deepEqual(roster.effective, ["coder", "reviewer"]);
  assert.deepEqual(roster.direct, ["coder"]);
  assert.equal(roster.directCount, 1);
  assert.equal(roster.effectiveCount, 2);
});

test("fetchGroupRoster keeps an absent list null rather than an empty one", async () => {
  // "The Gateway sent no list" and "the list is empty" drive opposite composer
  // states — no autocomplete at all versus an empty one.
  setHttpHandler(() => ({ room: "alpha", direct_count: null, effective_count: null }));
  const roster = await teamops.fetchGroupRoster("alpha");
  assert.equal(roster.effective, null);
  assert.equal(roster.direct, null);
  assert.equal(roster.directCount, null);
  assert.equal(roster.effectiveCount, null);
});

test("listGroups reports the routing mode and moderator when the Gateway sends them", async () => {
  setHttpHandler(() => ({
    rooms: [{ name: "alpha", members: [], status: "active", mode: "mention", moderator: "coder" }],
  }));
  const [room] = await teamops.listGroups();
  assert.equal(room.mode, "mention");
  assert.equal(room.moderator, "coder");
});

test("listGroups leaves mode and moderator undefined when the Gateway omits them", async () => {
  // An older Gateway without those fields must not invent a default mode.
  setHttpHandler(() => ({ rooms: [{ name: "alpha", members: [], status: "active" }] }));
  const [room] = await teamops.listGroups();
  assert.equal(room.mode, undefined);
  assert.equal(room.moderator, undefined);
});

// ---------------------------------------------------------------------------
// Restart recovery (plan 3.1): the one server-written marker, keyed verbatim.
// ---------------------------------------------------------------------------

test("only the Gateway's restart terminal_reason marks a plan restart-recovered", () => {
  assert.equal(teamops.SWARM_RESTART_RECOVERED_REASON, "process_restart_requires_resume");
  assert.equal(
    teamops.isRestartRecoverable({
      status: "paused",
      terminalReason: "process_restart_requires_resume",
    }),
    true,
  );
  // A pause without a reason, an operator's reason, or a non-paused status
  // must never render as "recovered" — the banner is keyed on the exact string.
  assert.equal(
    teamops.isRestartRecoverable({ status: "paused", terminalReason: undefined }),
    false,
  );
  assert.equal(
    teamops.isRestartRecoverable({ status: "paused", terminalReason: "operator_paused" }),
    false,
  );
  assert.equal(
    teamops.isRestartRecoverable({
      status: "running",
      terminalReason: "process_restart_requires_resume",
    }),
    false,
  );
  assert.equal(
    teamops.isRestartRecoverable({ status: "completed", terminalReason: undefined }),
    false,
  );
});

test("swarmAction forwards an explicit body (the abandon reason) and posts to the one route", async () => {
  const calls = [];
  setHttpHandler(async (path, method, payload) => {
    calls.push({ path, method, payload });
    return {};
  });
  await teamops.swarmAction("swm-1", "cancel", { reason: "abandoned_after_restart" });
  await teamops.swarmAction("swm-1", "resume");
  assert.deepEqual(calls, [
    {
      path: "/swarms/swm-1/cancel",
      method: "POST",
      payload: { reason: "abandoned_after_restart" },
    },
    { path: "/swarms/swm-1/resume", method: "POST", payload: {} },
  ]);
});

// ── The rendered swarm list and work board ─────────────────────────────────

const component = readFileSync(
  new URL("../../src/components/sections/TeamOpsSection.tsx", import.meta.url),
  "utf8",
);
// The company surface (work board, briefing, status) now lives in its own panel.
const companyPanel = readFileSync(
  new URL("../../src/components/teamops/company-panel.tsx", import.meta.url),
  "utf8",
);
// The agent inbox now lives in its own panel.
const inboxPanel = readFileSync(
  new URL("../../src/components/teamops/inbox-panel.tsx", import.meta.url),
  "utf8",
);
// The swarm list, its lifecycle verbs and its sub-panels now live here.
const swarmPanel = readFileSync(
  new URL("../../src/components/teamops/swarms-panel.tsx", import.meta.url),
  "utf8",
);
// The group-room surface now lives in its own panel.
const groupsPanel = readFileSync(
  new URL("../../src/components/teamops/groups-panel.tsx", import.meta.url),
  "utf8",
);

test("every swarm verb is locked while one swarm request is in flight", () => {
  // The guard refuses a second request (`if (busySwarm) return;`), so the
  // buttons of every other swarm must be disabled too - they used to look
  // enabled and do nothing.
  assert.match(swarmPanel, /if \(busySwarm\) return;/);
  assert.match(swarmPanel, /const locked = busySwarm !== null;/);
  const verbs = swarmPanel.slice(
    swarmPanel.indexOf("swarmActions(s.status).map"),
    swarmPanel.indexOf("{openSwarmBoard", swarmPanel.indexOf("swarmActions(s.status).map")),
  );
  assert.ok(verbs.length > 0, "the swarm verb block is present");
  assert.match(verbs, /disabled=\{locked\}/);
  assert.doesNotMatch(verbs, /disabled=\{busy\}/);
  // Only the acting swarm says it is working.
  assert.match(verbs, /\{busy \? "Working…" : SWARM_ACTION_LABEL\[a\]\}/);
  // A verb on a non-acting swarm says why it is locked, rather than looking
  // like an enabled control that does nothing.
  assert.match(verbs, /Another swarm's request is still in flight/);
  // The Abandon control goes through the same guard, so it is locked too.
  const abandon = swarmPanel.slice(
    swarmPanel.indexOf("Abandon"),
    swarmPanel.indexOf("swarmActions(s.status).map"),
  );
  assert.ok(abandon.length > 0, "the Abandon control is present");
  assert.match(abandon, /disabled=\{locked\}/);
});

test("the work board discloses its 12-card cap and can show the rest", () => {
  // The column header counted every card while only 12 were rendered and
  // nothing said so.
  assert.match(
    companyPanel,
    /const \[expandedColumns, setExpandedColumns\] = useState<Record<string, boolean>>\(\{\}\);/,
  );
  assert.match(
    companyPanel,
    /col\.items\.slice\(0, expandedColumns\[col\.id\] \? col\.items\.length : 12\)/,
  );
  assert.match(companyPanel, /Show all \$\{col\.items\.length\} cards \(12 shown\)/);
  assert.match(companyPanel, /"Show the first 12"/);
  // The disclosure only appears past the cap: a column of exactly 12 has
  // nothing hidden, so it must not offer to show more.
  assert.match(companyPanel, /col\.items\.length > 12 && \(/);
});

// ── UX6-5: the agent inbox must not turn a failed read into a zero ─────────

test("the agent inbox never renders a failed or loading read as a zero or an empty state", () => {
  const start = inboxPanel.indexOf("function InboxPanel");
  assert.ok(start > 0, "InboxPanel is present");
  const inbox = inboxPanel.slice(start);

  // A count is a measurement: "(…)" while reading, "(?)" after a failure -
  // never "(0)", which claims the server reported an empty list.
  assert.match(inbox, /Who's in this chat \(\{readCount\(roster\)\}\)/);
  assert.match(inbox, /Inbox: \{who\} \(\{readCount\(msgs\)\}\)/);

  // A failed roster read keeps its reason on screen and can be retried.
  assert.match(inbox, /loading=\{roster\.status === "loading"\}/);
  assert.match(inbox, /error=\{\s*roster\.status === "error"/);
  assert.match(inbox, /onRetry=\{\(\) => void loadRoster\(\)\}/);

  // Same for the mailbox: failure stays failure, with a retry for that agent.
  assert.match(inbox, /error=\{msgs\.status === "error"/);
  assert.match(inbox, /onRetry=\{\(\) => void loadInbox\(who\)\}/);

  // "Nobody registered yet" and "No messages" are claims about a SUCCESSFUL
  // read that returned nothing - only reachable through a measured empty.
  assert.match(inbox, /empty=\{roster\.status === "ready" && roster\.value\.length === 0\}/);
  assert.match(inbox, /empty=\{msgs\.status === "ready" && msgs\.value\.length === 0\}/);
});

// ── UX6-7: a failed group-room read must not stick without a retry ─────────

test("a failed group-room read stays a failure, offers Retry, and a later success clears it", () => {
  const start = groupsPanel.indexOf("const loadGroupMessages = async");
  assert.ok(start > 0, "the group room read block is present");
  const block = groupsPanel.slice(start);

  // One read path serves the first open and every retry.
  assert.match(block, /const loadGroupMessages = async \(name: string\)/);
  // A null (failed) read is not "loaded": reopening asks the server again
  // instead of leaving the room stuck on the old error.
  assert.match(block, /groupMsgs\[name\] == null/);
  // A success writes the list AND clears the failure that preceded it.
  assert.match(block, /setGroupMsgError\(\(prev\) => \(\{ \.\.\.prev, \[name\]: null \}\)\)/);
  // The error branch is actionable, not just red text.
  assert.match(groupsPanel, /onClick=\{\(\) => void loadGroupMessages\(g\.name\)\}/);
});

// ── UX6-15: one card move locks every arrow, and says why ──────────────────

test("the work board locks every card's arrows while one move is saving, and says why", () => {
  const start = companyPanel.indexOf("function KanbanBoard");
  assert.ok(start > 0, "KanbanBoard is present");
  const board = companyPanel.slice(start);

  // `move` refuses every second press (`if (busyCard) return;`), so an arrow
  // left enabled on another card would silently drop the click.
  assert.match(board, /if \(busyCard\) return;/);
  assert.match(board, /const locked = busyCard !== null;/);
  assert.match(board, /disabled=\{!back \|\| locked\}/);
  assert.match(board, /disabled=\{!fwd \|\| locked\}/);
  // The lock is explained, not just applied.
  assert.match(board, /Another card's move is still saving/);
});
