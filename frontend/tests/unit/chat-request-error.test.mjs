import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl } from "../support/test-modules.mjs";

const { createApiClient, ApiClientError } = await import(
  moduleUrl("api-client")
);
const { consumeChatStream, StreamRunFailure } = await import(
  moduleUrl("chat-stream")
);
const { chatSupportId } = await import(moduleUrl("chat-support-id"));
const { emptyTodoPlan } = await import(moduleUrl("sse-reducer"));
const { newIdempotencyKey, sendIdempotent } = await import(
  moduleUrl("idempotency")
);
// The send path coalesces stream events through this helper; bind the real one
// so the harness exercises the same batching semantics as the component.
const { createFrameBatcher } = await import(moduleUrl("frame-batch"));
// The swarm branch's decision builder. `sendMessage` evaluates it
// unconditionally (only the branch that spends its result is gated by
// `kind`), so the harness binds the REAL one rather than a shape-compatible
// stub — a stub would silently accept an input the shipped composer rejects.
const { buildSwarmSendRequest, SWARM_RUN_ASYNC_BODY } = await import(
  moduleUrl("swarm-send")
);
const { pick } = await import(moduleUrl("http"));
const { confirmApprovalPause } = await import(moduleUrl("utilities"));

const compile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
  }).outputText;
// `chat-request-error.ts` now imports `./chat-support-id`, so it is loaded
// through `moduleUrl` rather than hand-transpiled: a raw data: URL has no base
// to resolve the relative specifier against. This suite transpiles the module
// itself (to drive the real ChatView send path) and `moduleUrl` does the same
// job for its dependencies.
const helperSource = readFileSync(
  new URL("../../src/lib/chat-request-error.ts", import.meta.url),
  "utf8",
).replace(
  /from "\.\/(api-client|sse-reducer|http|chat-support-id)"/g,
  (_, dependency) => `from "${moduleUrl(dependency)}"`,
);
const { chatRequestErrorMessage } = await import(
  `data:text/javascript;base64,${Buffer.from(compile(helperSource)).toString("base64")}`
);
const source = [
  readFileSync(new URL("../../src/components/ChatView.tsx", import.meta.url), "utf8"),
  readFileSync(
    new URL("../../src/components/chat/use-send-message.ts", import.meta.url),
    "utf8",
  ),
].join("\n");
const ast = ts.createSourceFile(
  "ChatView.tsx",
  source,
  ts.ScriptTarget.Latest,
  true,
  ts.ScriptKind.TSX,
);
let sendSource;
function visit(node) {
  if (
    ts.isVariableDeclaration(node) &&
    node.name.getText(ast) === "sendMessage"
  ) {
    sendSource = node.initializer.getText(ast);
  }
  ts.forEachChild(node, visit);
}
visit(ast);
assert.ok(sendSource);

// The send path composes helper declarations that live in sibling modules.
// They are sliced from the real sources with the same AST walk as `sendMessage`
// above and evaluated in the harness scope, so the executable pin runs the
// shipped helper code instead of a copy that could drift from it.
const HELPER_MODULES = [
  "send-thread-admission.ts",
  "send-run-request.ts",
  "send-run-session.ts",
  "send-swarm.ts",
  "send-failure.ts",
];
const helperDeclarations = HELPER_MODULES.flatMap((file) => {
  const helperFileSource = readFileSync(
    new URL(`../../src/components/chat/${file}`, import.meta.url),
    "utf8",
  );
  const helperAst = ts.createSourceFile(
    file,
    helperFileSource,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TS,
  );
  return helperAst.statements
    .filter(
      (statement) =>
        ts.isFunctionDeclaration(statement) && statement.name !== undefined,
    )
    .map((statement) =>
      statement.getText(helperAst).replace(/^export\s+/, ""),
    );
});
const sendHelperSource = helperDeclarations.join("\n\n");
// The pin reads the composed send path: `sendMessage` plus the helper
// declarations it calls. A slice that moved keeps its regex byte-identical.
const sendPathSource = [sendSource, sendHelperSource].join("\n");
assert.match(sendPathSource, /on_disconnect:\s*["']continue["']/);

async function send(
  fetchResponse,
  {
    draft = "  retry me  ",
    newerDraft = "",
    abort = false,
    failPostStream = false,
    navigateMidStream = false,
    activeThreadId = "thread-1",
    failCreateThread = false,
    approvalPause = null,
  } = {},
) {
  const state = {
    messages: [],
    threads: [],
    saved: [],
    input: draft,
    error: null,
    loading: false,
    suggestions: [],
    followUps: 0,
    runs: 0,
    autoplay: 0,
    fetchCalls: 0,
    createThreadCalls: 0,
    pauseReads: [],
    runFailureReads: [],
  };
  const setter = (key) => (value) => {
    state[key] = typeof value === "function" ? value(state[key]) : value;
  };
  const abortRef = { current: null };
  // Bumped by user navigation. The test can raise it mid-stream to simulate the
  // user opening a different conversation while a run is still streaming.
  const runGenerationRef = { current: 0 };
  // The committed selection the send path reads after a late answer. Navigation
  // moves it to the newly opened thread, exactly as the shell's ref does.
  const activeThreadIdRef = { current: activeThreadId };
  // Byte-level liveness clock behind the silence notice. Exposed on `state`
  // so a test can assert the run-start reset, which is what stops a clock left
  // dead by the previous turn from announcing a stall in this one.
  const lastByteAtRef = { current: null };
  state.lastByteAtRef = lastByteAtRef;
  let controllerAborted = false;
  const dependencies = {
    activeThreadId,
    isLoading: false,
    activeBot: null,
    selectedModel: "model",
    planMode: false,
    suggestionsOn: true,
    messages: [],
    threads: state.threads,
    abortRef,
    runGenerationRef,
    lastByteAtRef,
    // The per-run reasoning effort. `sendMessage` reads it to decide whether to
    // put `reasoning_effort` in the run's `configurable`, so a missing binding
    // here would throw inside the request and mask every status-code assertion
    // below behind a generic "request could not be completed". No scenario here
    // exercises a non-default effort, so the unset value is the honest one.
    reasoningEffort: "default",
    DEFAULT_EFFORT: "default",
    // The composer selection drives both delegation limits and `autonomous`.
    // Keep the harness explicitly off; the old `delegationEnabled` name is no
    // longer read by ChatView and left `delegationMode` unbound, masking every
    // request outcome as a generic network failure.
    delegationMode: "off",
    subagentConcurrency: 3,
    subagentTotal: 6,
    setInput: setter("input"),
    setIsLoading: setter("loading"),
    setRequestError: setter("error"),
    setMessages: setter("messages"),
    setSuggestions: setter("suggestions"),
    setUsage: () => {},
    // Live subagent receipt; this harness only needs it to be settable.
    setSubagentTasks: setter("subagentTasks"),
    // The pinned-swarm board setter. `sendMessage` clears it at the start of
    // every run (the previous turn's swarm is not this run's work), so an
    // unbound name throws a ReferenceError *inside* the request and masks
    // every status-code assertion below behind a generic failure — the same
    // masking this harness already guards against for `setStreamReconnect`.
    setPinnedSwarmId: setter("pinnedSwarmId"),
    // The swarm dispatch branch. `sendMessage` evaluates
    // `buildSwarmSendRequest({...})` before the `kind` gate on every call, so
    // these bindings must resolve even in scenarios that never dispatch a
    // swarm. The toggle stays off; `send` is referenced only inside the gated
    // branch and refuses loudly if a future scenario reaches it without
    // wiring a transport.
    swarmModeEnabled: false,
    swarmMode: "auto",
    swarmConcurrency: 3,
    buildSwarmSendRequest,
    SWARM_RUN_ASYNC_BODY,
    pick,
    send: async () => {
      throw new Error("send() reached: this suite keeps swarm mode off");
    },
    // `sendMessage` resets the live execution plan at the start of every run.
    // The setter follows the standard state-stub pattern; `emptyTodoPlan` is
    // the reducer's real value (loaded via `moduleUrl`), so the harness cannot
    // drift from the shape the plan panel actually renders.
    setLivePlan: setter("livePlan"),
    // The stream-reconnect banner setter. `sendMessage` writes it from its
    // retry/reconnect callbacks, so an unbound name throws a ReferenceError
    // *inside* the request and masks every status-code assertion below behind
    // a generic failure — the same masking this harness already guards against
    // for `reasoningEffort`. Only the setter is injected: the state value is
    // read once, in the render, never inside `sendMessage`.
    setStreamReconnect: setter("streamReconnect"),
    setThreads: setter("threads"),
    setActiveThreadId: setter("activeThreadId"),
    // The run session receives the committed selection ref at its call site
    // (it reads it only when a run finishes after its thread was reopened), so
    // the identifier is evaluated on every send.
    activeThreadIdRef,
    // The draft admission helper receives this setter at the call site, so the
    // identifier is evaluated on every send even when the thread is already a
    // server id and the helper never writes it. Unbound, it masks every
    // status-code assertion behind a generic ReferenceError.
    setPendingProjectId: setter("pendingProjectId"),
    pendingProjectId: null,
    draftProjectScope: (projectId) => ({ projectId, workspace: null }),
    localThreadMetaRef: { current: {} },
    upsertLocalThread: async () => {},
    remapThreadId: async () => null,
    createThread: async () => {
      state.createThreadCalls++;
      if (failCreateThread) throw new Error("Gateway unavailable");
      return "server-thread";
    },
    flash: (message) => { state.flash = message; },
    errMsg: (error) => error.message,
    emptyTodoPlan,
    autoTriggerCommand: async () => null,
    appendLocalMessages: (_tid, messages) => state.saved.push(...messages),
    persistLocalHistory: async (operation) => {
      await operation();
      return true;
    },
    chatRequestErrorMessage,
    // The durable run record is read only when the SSE error frame carried no
    // reason. Record the read so a test can prove the order (SSE first, record
    // second) and that the reason reaches the card.
    readRunFailure: async (threadId, runId) => {
      state.runFailureReads.push({ threadId, runId });
      return "provider `vireonix` failed: HTTP 502: upstream unavailable";
    },
    confirmApprovalPause: (threadId, runId) => confirmApprovalPause(threadId, runId, async (path) => {
      state.pauseReads.push(path);
      return path.endsWith("/review") ? { data: approvalPause ? [approvalPause] : [] }
        : { id: runId, thread_id: threadId, state: "awaiting_approval", cancel_requested: false };
    }),
    listThreadRuns: async () => {
      state.runs++;
      return [];
    },
    fetchTokenUsage: async () => {
      if (failPostStream) {
        abortRef.current.abort();
        controllerAborted = abortRef.current.signal.aborted;
        throw new Error("secret usage diagnostics");
      }
      return null;
    },
    suggestFollowUps: async () => {
      state.followUps++;
      return ["Next?"];
    },
    // Module-scope bindings sendMessage now references (TTS autoplay). Injected
    // default OFF — mirrors the shipped config/localStorage default, so the
    // real consumer must never fire in any scenario below.
    readAutoplayEnabled: () => false,
    autoplaySpeak: async () => {
      state.autoplay++;
      return false;
    },
    updateLion: () => {},
    fetch: async (url, init) => {
      state.fetchCalls++;
      if (newerDraft) state.input = newerDraft;
      if (abort) abortRef.current.abort();
      if (navigateMidStream) {
        runGenerationRef.current += 1;
        activeThreadIdRef.current = "thread-2";
      }
      return fetchResponse(abortRef.current, url, init);
    },
  };
  Object.assign(dependencies, {
    ApiClientError,
    // `sendMessage` names both of these in its catch block, so the harness
    // supplies the real ones. A stubbed `StreamRunFailure` would make every
    // `instanceof` check false and silently skip the support-id path.
    StreamRunFailure,
    chatSupportId,
    // Module-scope bindings `sendMessage` references for idempotent run
    // admission. The real `sendIdempotent` is required, not a stub: a
    // passthrough would silently drop the `Idempotency-Key` header and the
    // bounded transport retry, which is the feature under test below.
    newIdempotencyKey,
    sendIdempotent,
    apiFetch: createApiClient({
      fetch: dependencies.fetch,
      getCookie: () => "",
    }),
    consumeChatStream: (response, options) =>
      consumeChatStream(response, {
        ...options,
        reconnect: async () => {
          throw new Error("Unexpected reconnect in legacy fixture");
        },
      }),
    // `sendMessage` owns one batcher per run and assigns it to this ref so an
    // unmount can cancel queued UI work. A plain ref object is all the send
    // path needs; the real cleanup effect is not part of the extracted code.
    createFrameBatcher,
    streamBatchRef: { current: null },
  });
  const run = new Function(
    ...Object.keys(dependencies),
    `${compile(`${sendHelperSource}\nconst sendMessage = ${sendSource};`)}; return sendMessage;`,
  )(...Object.values(dependencies));
  await run(draft);
  if (failPostStream) assert.equal(controllerAborted, true);
  assert.equal(state.loading, false);
  assert.equal(abortRef.current, null);
  assert.equal(state.autoplay, 0); // autoplay default OFF ⇒ consumer never invoked
  return state;
}

function assertFailed(state, { partial = "" } = {}) {
  assert.equal(
    state.messages.filter((message) => message.role === "assistant").length,
    0,
  );
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    partial ? 1 : 0,
  );
  assert.equal(state.followUps, 0);
  assert.equal(state.runs, 0);
  assert.equal(state.error.threadId, "thread-1");
  assert.equal(state.error.draft, "  retry me  ");
}

for (const status of [400, 401, 403, 404, 429, 500, 502, 503]) {
  test(`HTTP ${status} never creates or persists invented success or reads the error body`, async () => {
    const state = await send(() => ({
      ok: false,
      status,
      get statusText() {
        throw new Error("secret status text read");
      },
      get body() {
        throw new Error("secret HTML body read");
      },
      text() {
        throw new Error("secret body read");
      },
    }));
    assertFailed(state);
    assert.match(state.error.message, new RegExp(`HTTP ${status}`));
    assert.equal(state.input, "  retry me  ");
    assert.equal(state.error.partial, "");
    assert.doesNotMatch(state.error.message, /secret|evaluated the workflow/);
  });
}

test("Gateway 5xx errors identify a server failure and direct users to Runs", () => {
  const message = chatRequestErrorMessage({ kind: "http", status: 500 });
  assert.match(message, /Gateway failed \(HTTP 500\)/);
  assert.match(message, /Your draft is preserved/);
  assert.match(message, /Check Runs.*before retrying/);
  assert.doesNotMatch(message, /Review your draft/);
});

function pendingToolStream() {
  const frames = [
    ["metadata", { run_id: "run-approval", thread_id: "thread-1" }],
    ["messages/partial", { id: "pending-assistant", type: "ai", content: "", tool_calls: [
      { id: "pending-call", name: "fs_write", args: { path: "proof.txt" } },
    ] }],
    ["error", { message: "Untrusted prose is not evidence of an approval pause" }],
  ];
  return new Response(frames.map(([event, data], index) => `id: ${index + 1}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`).join(""),
    { headers: { "Content-Type": "text/event-stream" } });
}

test("a server-confirmed approval pause keeps the exact pending call visible and never claims completion", async () => {
  const approvalPause = { id: "apr-confirmed", thread_id: "thread-1", run_id: "run-approval", call_id: "pending-call", tool: "fs_write",
    argument_digest: "a".repeat(64), risk: "mutating", state: "pending", reason: null, decision_scope: null,
    created_at: "2026-11-01T00:00:00Z", expires_at: null, decided_at: null, actor: null };
  const state = await send(pendingToolStream, { approvalPause });
  const messages = state.messages.filter((message) => message.role === "assistant");
  assert.equal(messages.length, 1);
  assert.equal(messages[0].toolCalls[0].id, "pending-call");
  assert.equal(messages[0].toolCalls[0].status, undefined);
  assert.equal(state.error.approvalId, approvalPause.id);
  assert.match(state.error.message, /waiting for an operator decision/);
  assert.doesNotMatch(state.error.message, /interrupted|Untrusted prose/);
  assert.equal(state.input, "", "an admitted paused request must not be restored as a new submission to retry");
  assert.equal(state.followUps, 0);
  assert.deepEqual(state.pauseReads, ["/approvals/review", "/runs/run-approval"]);
  assert.equal(state.saved.filter((message) => message.role === "assistant").length, 1);
});

test("an unconfirmed stream error retains tool evidence without guessing an approval pause", async () => {
  const state = await send(pendingToolStream);
  assert.equal(state.error.approvalId, undefined);
  assert.equal(state.messages.filter((message) => message.role === "assistant").length, 0);
  assert.equal(state.error.partialTools.length, 1);
  assert.equal(state.error.partialTools[0].id, "pending-call");
  assert.equal(state.error.partialTools[0].status, undefined);
  assert.match(state.error.message, /interrupted/);
  assert.equal(state.followUps, 0);
});

function sseStream(frames) {
  return new Response(
    frames
      .map(([event, data], index) =>
        `id: ${index + 1}\nevent: ${event}\ndata: ${JSON.stringify(data)}\n\n`)
      .join(""),
    { headers: { "Content-Type": "text/event-stream" } },
  );
}

test("a stream error's own reason and support id reach the card without a run-record read", async () => {
  const state = await send(() =>
    sseStream([
      ["metadata", { run_id: "run-1", thread_id: "thread-1" }],
      ["error", {
        code: "run_failed",
        message: "provider `openrouter` rate limited (retry after 1000ms)",
        correlation_id: "req-abc",
      }],
    ]),
  );
  assert.match(
    state.error.message,
    /Server reason: provider `openrouter` rate limited \(retry after 1000ms\)/,
  );
  assert.match(state.error.message, /Support id: req-abc/);
  assert.equal(state.runFailureReads.length, 0);
});

test("a stream error with no reason reads the run record and shows its cause", async () => {
  const state = await send(() =>
    sseStream([
      ["metadata", { run_id: "run-2", thread_id: "thread-1" }],
      ["error", { code: "run_failed" }],
    ]),
  );
  assert.deepEqual(state.runFailureReads, [
    { threadId: "thread-1", runId: "run-2" },
  ]);
  assert.match(
    state.error.message,
    /Server reason: provider `vireonix` failed: HTTP 502: upstream unavailable/,
  );
});

test("a failed first-thread admission preserves the draft and never posts a run to a local id", async () => {
  const state = await send(
    () => { throw new Error("the run endpoint must not be called"); },
    { activeThreadId: null, failCreateThread: true },
  );
  assert.equal(state.fetchCalls, 0);
  assert.equal(state.runs, 0);
  assert.equal(state.saved.length, 1);
  assert.equal(state.saved[0].role, "user");
  assert.equal(state.input, "  retry me  ");
  assert.match(state.error.message, /request could not be completed/i);
  assert.match(state.error.threadId, /^local-/);
});

test("retrying a local-only draft re-attempts server admission before any run request", async () => {
  const state = await send(
    () => { throw new Error("the run endpoint must not be called"); },
    { activeThreadId: "local-retry", failCreateThread: true },
  );
  assert.equal(state.createThreadCalls, 1);
  assert.equal(state.fetchCalls, 0);
  assert.equal(state.runs, 0);
  assert.equal(state.input, "  retry me  ");
});

test("Gateway error details are shown safely and credential values are redacted", () => {
  const message = chatRequestErrorMessage({
    kind: "http",
    status: 404,
    detail: "Run route missing. Bearer abc123 api_key=private <script>bad</script>",
  });
  assert.match(message, /Reason: Run route missing\./);
  assert.match(message, /Bearer \[redacted\]/);
  assert.match(message, /api_key=\[redacted\]/);
  assert.doesNotMatch(message, /abc123|private|<script>|bad/);
  const tooLong = chatRequestErrorMessage({ kind: "http", status: 500, detail: "x".repeat(400) });
  assert.ok(tooLong.length < 700);
});

test("invalid statuses and untrusted details cannot enter the message", () => {
  for (const status of [
    undefined,
    NaN,
    Infinity,
    -1,
    600,
    500.5,
    "<script>secret</script>",
    {
      toString() {
        throw Error("coercion");
      },
    },
  ]) {
    const message = chatRequestErrorMessage({
      kind: "http",
      status,
      message: "secret",
      body: "<html>secret</html>",
    });
    assert.doesNotMatch(message, /HTTP|secret|html|script/);
  }
});

test("an incomplete response never claims a local archive write succeeded when it failed", () => {
  const message = chatRequestErrorMessage({
    kind: "stream",
    partialArchived: false,
  });
  assert.match(message, /could not be added to the local history archive/);
  assert.doesNotMatch(message, /is kept in the local history archive/);
});

test("a server-reported stream reason is shown, sanitized, and never invented", () => {
  const message = chatRequestErrorMessage({
    kind: "stream",
    detail: "provider `openrouter` rate limited (retry after 1000ms)",
  });
  assert.match(
    message,
    /Server reason: provider `openrouter` rate limited \(retry after 1000ms\)\./,
  );
  // The reason goes through the same redaction as an HTTP detail.
  const unsafe = chatRequestErrorMessage({
    kind: "stream",
    detail: "Bearer sk-secret <script>alert(1)</script> api_key=private",
  });
  assert.doesNotMatch(unsafe, /sk-secret|alert\(1\)|private|<script>/);
  assert.match(unsafe, /Bearer \[redacted\]/);
  assert.match(unsafe, /api_key=\[redacted\]/);
  // No reason reported means no cause is guessed.
  assert.doesNotMatch(chatRequestErrorMessage({ kind: "stream" }), /Server reason/);
});

test("fetch exceptions are visible, sanitized, and preserve a newer draft", async () => {
  const state = await send(
    () => {
      throw new Error("Bearer secret <html>private</html>");
    },
    { newerDraft: "new draft" },
  );
  assertFailed(state);
  assert.equal(state.input, "new draft");
  assert.match(state.error.message, /connection/);
  assert.doesNotMatch(state.error.message, /Bearer|secret|html|private/);
});

test("a transport failure on admission is retried under the same Idempotency-Key", async () => {
  // The Gateway accepts `Idempotency-Key` on thread-scoped run
  // admission and resolves a reused key to the same run, so a
  // retry of a POST whose response was lost is a resume, not a
  // duplicate run. This drives the real extracted `sendMessage`
  // path: the key must be generated per send, carried on the
  // POST, and reused verbatim across the retry.
  const attempts = [];
  let failures = 1;
  const state = await send((_controller, _url, init) => {
    attempts.push({
      url: _url,
      key: new Headers(init?.headers).get("Idempotency-Key"),
      body: typeof init?.body === "string" ? init.body : null,
    });
    if (failures-- > 0) throw new Error("connection reset");
    return new Response("answer after retry");
  });
  assert.equal(attempts.length, 2);
  assert.equal(attempts[0].url, "/api/threads/thread-1/runs/stream");
  assert.equal(attempts[1].url, attempts[0].url);
  assert.match(attempts[0].key ?? "", /^[0-9a-f-]{36}$/);
  assert.equal(attempts[1].key, attempts[0].key);
  assert.equal(attempts[1].body, attempts[0].body);
  // The retried admission succeeded and streamed a real answer.
  assert.equal(state.error, null);
  assert.equal(state.messages.at(-1).content, "answer after retry");
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    1,
  );
});

for (const partial of ["", "actual partial answer"]) {
  test(`stream failure with ${partial ? "partial content" : "no content"} is not treated as completed success`, async () => {
    let reads = 0;
    let released = false;
    const state = await send(() => ({
      ok: true,
      body: {
        getReader: () => ({
          read: async () => {
            if (partial && reads++ === 0)
              return { done: false, value: new TextEncoder().encode(partial) };
            throw new Error("secret transport diagnostics");
          },
          releaseLock: () => {
            released = true;
          },
        }),
      },
    }));
    assertFailed(state, { partial });
    assert.equal(state.error.partial, partial);
    assert.match(
      state.error.message,
      /interrupted.*incomplete.*local history archive/,
    );
    assert.doesNotMatch(state.error.message, /secret/);
    assert.equal(released, true);
  });
}

for (const body of [
  null,
  new ReadableStream({
    start(controller) {
      controller.close();
    },
  }),
]) {
  test(`successful HTTP with ${body ? "empty" : "missing"} body is not an assistant success`, async () => {
    const state = await send(() => ({ ok: true, body }));
    assertFailed(state);
    assert.match(state.error.message, /no response content/);
  });
}

test("local abort is reported without claiming confirmed server cancellation", async () => {
  const state = await send(
    () => {
      throw new DOMException("secret", "AbortError");
    },
    { abort: true },
  );
  assertFailed(state);
  assert.match(
    state.error.message,
    /stopped locally.*cancellation is not confirmed/,
  );
});

test("late Stop during post-stream metadata failure keeps and saves the delivered answer", async () => {
  const state = await send(() => new Response("complete answer"), {
    failPostStream: true,
  });
  assert.equal(state.error, null);
  assert.equal(state.messages.at(-1).content, "complete answer");
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    1,
  );
  assert.equal(state.input, "");
});

test("mid-stream Stop with partial content shows stopped error with partial preserved", async () => {
  let reads = 0;
  const state = await send((controller) => ({
    ok: true,
    body: {
      getReader: () => ({
        read: async () => {
          if (reads++ === 0)
            return {
              done: false,
              value: new TextEncoder().encode("partial before stop"),
            };
          controller.abort();
          throw new DOMException("secret", "AbortError");
        },
        releaseLock: () => {},
      }),
    },
  }));
  assertFailed(state, { partial: "partial before stop" });
  assert.equal(state.error.partial, "partial before stop");
  assert.match(state.error.message, /stopped locally.*local history archive/);
  assert.equal(state.input, "  retry me  ");
});

test("successful streamed content is preserved and saved once", async () => {
  const state = await send(() => new Response("real answer"));
  assert.equal(state.error, null);
  assert.equal(state.input, "");
  assert.equal(state.messages.at(-1).content, "real answer");
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    1,
  );
  assert.equal(state.saved.at(-1).content, "real answer");
  assert.equal(state.followUps, 1);
});

test("a run that outlives its conversation is archived but never repaints the next thread", async () => {
  // The user opens another conversation while this run is still streaming.
  const state = await send(() => new Response("answer for the old thread"), {
    navigateMidStream: true,
  });
  // The transcript is real history, so it is saved on this computer...
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    1,
  );
  assert.equal(state.saved.at(-1).content, "answer for the old thread");
  // ...but no per-thread UI state is written into the newly opened thread.
  assert.equal(
    state.messages.filter((message) => message.role === "assistant").length,
    0,
  );
  assert.equal(state.suggestions.length, 0);
  assert.equal(state.error, null);
  // The workspace-wide in-flight flag must still clear, or the composer wedges.
  assert.equal(state.loading, false);
});

test("a failure in a navigated-away run archives the partial answer without showing its retry panel", async () => {
  let reads = 0;
  const state = await send(
    () => ({
      ok: true,
      body: {
        getReader: () => ({
          read: async () => {
            if (reads++ === 0)
              return {
                done: false,
                value: new TextEncoder().encode("partial before leaving"),
              };
            throw new Error("secret transport diagnostics");
          },
          releaseLock: () => {},
        }),
      },
    }),
    { navigateMidStream: true },
  );
  // Partial history is preserved locally...
  assert.equal(
    state.saved.filter((message) => message.role === "assistant").length,
    1,
  );
  // ...but the retry/draft panel belongs to the thread that is no longer open.
  assert.equal(state.error, null);
  // The composer was cleared optimistically when the run started; restoring the
  // draft now would paste it into the newly opened thread.
  assert.equal(state.input, "");
  assert.equal(state.loading, false);
});

test("error UI is thread-scoped, accessible, and uses plain text for incomplete content", () => {
  assert.match(
    source,
    /requestError &&\s+requestError\.threadId === activeThreadId/,
  );
  assert.match(source, /role="alert"/);
  assert.match(source, /<ErrorBox\s+message=\{requestError.message\}/);
  assert.match(source, /<pre[^>]*>\s*\{requestError\.partial\}\s*<\/pre>/);
  assert.doesNotMatch(
    source,
    /has received your request and evaluated the workflow/,
  );
});

test("each run seeds its own silence clock, so a clock left dead by the last turn cannot announce a stall", async () => {
  const state = await send(() => ({
    ok: true,
    body: {
      getReader: () => ({
        read: async () => ({ done: true }),
        releaseLock: () => {},
      }),
    },
  }));
  const at = state.lastByteAtRef.current;
  // `null` would mean "no reading" and render no notice at all — the run must
  // start from a real timestamp, and it must be THIS run's.
  assert.ok(
    typeof at === "number" && Number.isFinite(at),
    "a run must begin with a byte reading",
  );
  assert.ok(
    Date.now() - at < 10_000,
    "the reading belongs to this run, not a previous turn",
  );
});

test("the silence notice is fed raw bytes, and the subagent stream mode is requested", () => {
  // Heartbeat comments parse to nothing, so a hook on parsed frames would
  // never fire during exactly the quiet period the notice exists to catch.
  assert.match(
    sendSource,
    /onActivity:\s*\(/,
    "ChatView must subscribe to byte arrivals",
  );
  assert.match(
    sendSource,
    /lastByteAtRef\.current\s*=\s*Date\.now\(\)/,
    "and reset the clock per run",
  );
  // Subagent `task_*` progress only arrives on the `custom` channel; without
  // it the transcript shows a spinner and nothing else during a delegation.
  assert.match(sendPathSource, /stream_mode:\s*\[[^\]]*"custom"/);
});
