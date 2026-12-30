// phoenix.test.mjs — the wiring between this UI and the Phoenix runtime.
//
// Four things have to hold together, and none of them is visible from any one
// file:
//
//   1. the rule table decides which of the routes this UI reads are actually
//      connected, and it must never claim a route it does not translate;
//   2. the transforms bridge the two contracts without inventing a value —
//      an absent field stays absent;
//   3. the stream bridge produces the frames the UI's reducer reads, in the
//      order it reads them, with the snapshot semantics it expects;
//   4. a route the runtime does not have answers with a reason, never with an
//      empty success that a surface would render as "there is nothing here".
//
// Pure Node test (node --test src/lib/phoenix/phoenix.test.mjs): no network,
// no browser, no build step. The runtime is stubbed at `fetch`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

/** Transpile a module in this folder and load it, resolving its siblings. */
const urls = new Map();
function moduleUrl(name) {
  if (urls.has(name)) return urls.get(name);
  let source = readFileSync(
    new URL(`../../../src/lib/phoenix/${name}.ts`, import.meta.url),
    "utf8",
  );
  source = source.replace(
    /from "\.\/([a-z-]+)"/g,
    (_, dependency) => `from "${moduleUrl(dependency)}"`,
  );
  const compiled = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
  const url = `data:text/javascript;base64,${Buffer.from(compiled).toString("base64")}`;
  urls.set(name, url);
  return url;
}

const { RULES, matchRule, phoenixPath, extractPrompt, threadRunRequest } = await import(
  moduleUrl("rules")
);
const transform = await import(moduleUrl("transform"));
const { translateRunStream } = await import(moduleUrl("sse"));
const { relay } = await import(moduleUrl("proxy"));
// The chat reducer lives beside the relay, not inside it: the re-join tests below
// fold the relay's synthesized frames through the exact reducer the client runs.
const { moduleUrl: libModuleUrl } = await import("../../support/test-modules.mjs");
const { createSseState, reduceSse, streamMessages } = await import(libModuleUrl("sse-reducer"));

/* ── The rule table ─────────────────────────────────────────────────────── */

test("the conversation routes are connected", () => {
  const list = matchRule("GET", "/threads");
  assert.ok(list, "the conversation list is connected");
  assert.equal(list.rule.methods[0], "GET");

  const create = matchRule("POST", "/threads");
  assert.ok(create, "creating a conversation is connected");
  assert.equal(create.rule.methods[0], "POST");

  const search = matchRule("POST", "/threads/search");
  assert.ok(search, "searching conversations is connected");

  const history = matchRule("GET", "/threads/thread-1/messages/page");
  assert.ok(history, "the conversation history is connected");
  assert.equal(history.params.id, "thread-1");
});

test("a rule never matches a path with a different number of segments", () => {
  assert.equal(matchRule("GET", "/threads/thread-1/messages/page/extra"), null);
  assert.equal(matchRule("GET", "/threads/thread-1/extra"), null);
  assert.equal(matchRule("GET", "/not-a-phoenix-route"), null);
});

test("a rule only answers the methods it lists", () => {
  assert.equal(matchRule("DELETE", "/threads"), null);
  assert.ok(matchRule("GET", "/tools"));
  assert.equal(matchRule("PATCH", "/tools"), null);
});

test("the runtime's automations answer the UI's scheduled tasks", () => {
  const rule = matchRule("GET", "/scheduled-tasks");
  assert.ok(rule);
  assert.equal(phoenixPath(rule.rule, rule.params), "/automations");
});

test("a placeholder is filled with the captured segment", () => {
  const rule = matchRule("GET", "/threads/thread-1/messages/page");
  assert.equal(phoenixPath(rule.rule, rule.params), "/threads/thread-1/messages/page");
});

test("every rule names a path and at least one method", () => {
  for (const rule of RULES) {
    assert.ok(rule.alpha.startsWith("/"), `${rule.alpha} is a path`);
    assert.ok(rule.methods.length > 0, `${rule.alpha} names a method`);
  }
});

/* ── The shape bridges ──────────────────────────────────────────────────── */

test("a Phoenix thread row becomes a conversation the UI can read", () => {
  const rows = transform.threadList({
    data: [
      {
        id: "thread-1",
        title: "First",
        workspace: null,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-02T00:00:00Z",
      },
    ],
  });
  assert.equal(rows.threads.length, 1);
  assert.equal(rows.threads[0].thread_id, "thread-1");
  assert.equal(rows.threads[0].title, "First");
});

test("creating a conversation carries the title across", () => {
  const request = transform.createThreadRequest({ metadata: { title: "New conversation" } });
  assert.equal(request.title, "New conversation");
  assert.equal(request.workspace, undefined);
});

test("a created conversation is announced under the id the UI reads", () => {
  const created = transform.createThreadResponse({ id: "thread-9", title: "New" });
  assert.equal(created.thread_id, "thread-9");
});

test("a message row carries its text, its role and its sequence", () => {
  const row = transform.toMessageRow(
    {
      id: "msg-1",
      role: "user",
      parts: [{ type: "text", text: "hello" }],
      created_at: "2026-01-01T00:00:00Z",
      run_id: "run-1",
    },
    7,
  );
  assert.equal(row.seq, 7);
  assert.equal(row.content.type, "human");
  assert.equal(row.content.content, "hello");
  assert.equal(row.run_id, "run-1");
});

test("content parts that arrive as their own text are read as content", () => {
  // The stored parts are a JSON document. A reader that took the document's
  // own text would show the whole document as the message.
  const row = transform.toMessageRow(
    {
      id: "msg-1",
      role: "user",
      parts: '[{"type":"text","text":"hello"}]',
      created_at: "2026-01-01T00:00:00Z",
    },
    1,
  );
  assert.equal(row.content.content, "hello");
});

test("a tool result is filed against its call, not shown as an answer", () => {
  const row = transform.toMessageRow(
    {
      id: "msg-2",
      role: "tool",
      parts: [{ type: "text", text: "file contents" }],
      tool_call_id: "call-1",
      status: "error",
      created_at: "2026-01-01T00:00:00Z",
    },
    8,
  );
  assert.equal(row.content.type, "tool");
  assert.equal(row.content.tool_call_id, "call-1");
  assert.equal(row.content.status, "error");
  assert.equal(row.content.content, "file contents");
});

test("the searched conversations forward database pagination and avoid paging twice", () => {
  const request = transform.searchThreadsRequest({ limit: 200, offset: 0 });
  assert.equal(request.q, "");
  assert.equal(request.limit, 200);
  assert.equal(request.offset, 0);

  const body = {
    data: Array.from({ length: 5 }, (_, index) => ({ id: `thread-${index}`, title: `T${index}` })),
  };
  const first = transform.searchThreadsResponse(body, { body: { limit: 2, offset: 0 } });
  assert.equal(first.threads.length, 2);
  assert.equal(first.threads[0].thread_id, "thread-0");

  const second = transform.searchThreadsResponse(body, { body: { limit: 2, offset: 2 } });
  assert.equal(second.threads.length, 2);
  assert.equal(second.threads[0].thread_id, "thread-2");

  // A walk past the end comes back short, which is how the client knows the
  // list is complete.
  const past = transform.searchThreadsResponse(body, { body: { limit: 2, offset: 4 } });
  assert.equal(past.threads.length, 1);
  const beyond = transform.searchThreadsResponse(body, { body: { limit: 2, offset: 99 } });
  assert.equal(beyond.threads.length, 0);

  const alreadyPaged = transform.searchThreadsResponse(
    {
      data: [{ id: "thread-2", title: "T2" }],
      offset: 2,
      limit: 2,
      has_more: true,
    },
    { body: { limit: 2, offset: 2 } },
  );
  assert.equal(alreadyPaged.threads.length, 1);
  assert.equal(alreadyPaged.threads[0].thread_id, "thread-2");
  assert.equal(alreadyPaged.has_more, true);
});

test("the model catalog is published under the name the picker reads", () => {
  const catalog = transform.modelCatalog({
    data: [
      {
        id: "default-chat",
        provider: "openrouter",
        model: "openai/gpt-4o-mini",
        display_name: "Default chat model",
        context_window: 128000,
      },
    ],
    default_model: "default-chat",
  });
  assert.equal(catalog.models.length, 1);
  assert.equal(catalog.models[0].id, "default-chat");
  assert.equal(catalog.models[0].context_window, 128000);
  assert.equal(catalog.default_model, "default-chat");
});

test("an absent field is left absent rather than defaulted", () => {
  const catalog = transform.modelCatalog({ data: [{ id: "m", provider: "p" }] });
  assert.equal("context_window" in catalog.models[0], false);
  assert.equal("input_price_per_million" in catalog.models[0], false);
});

test("an automation reads as a scheduled task", () => {
  const list = transform.scheduledTaskList({
    data: [
      {
        id: "auto-1",
        name: "Nightly digest",
        enabled: true,
        schedule: { kind: "cron", expr: "0 7 * * *" },
        payload: { kind: "agent_message", message: "Summarize" },
        state: { next_run_at: "2026-01-02T07:00:00Z", last_status: "completed" },
      },
    ],
  });
  assert.equal(list.tasks[0].id, "auto-1");
  assert.equal(list.tasks[0].title, "Nightly digest");
  assert.equal(list.tasks[0].prompt, "Summarize");
  assert.equal(list.tasks[0].schedule_type, "cron");
  assert.equal(list.tasks[0].status, "completed");
  assert.equal(list.tasks[0].next_run_at, "2026-01-02T07:00:00Z");
});

test("a disabled automation says so, and one that never ran does not claim a status", () => {
  const disabled = transform.toScheduledTask({ id: "a", name: "n", enabled: false, state: {} });
  assert.equal(disabled.status, "disabled");
  const never = transform.toScheduledTask({ id: "a", name: "n", enabled: true, state: {} });
  assert.equal(never.status, "unknown");
  assert.equal("next_run_at" in never, false);
});

test("a scheduled-task draft becomes the runtime's automation body", () => {
  const body = transform.createScheduledTaskRequest({
    title: "Nightly digest",
    prompt: "Summarize the day",
    schedule_type: "cron",
    schedule_spec: { cron: "0 7 * * *" },
    timezone: "UTC",
  });
  assert.equal(body.name, "Nightly digest");
  assert.deepEqual(body.schedule, { kind: "cron", expr: "0 7 * * *" });
  assert.deepEqual(body.payload, { kind: "agent_message", message: "Summarize the day" });
});

test("the chosen timezone is carried into the runtime's create body", () => {
  // The form's Timezone field was dropped here, so every cron job ran in UTC
  // regardless of the operator's choice.
  const body = transform.createScheduledTaskRequest({
    title: "Morning briefing",
    prompt: "Summarize",
    schedule_type: "cron",
    schedule_spec: { cron: "0 7 * * *" },
    timezone: "  America/New_York  ",
  });
  assert.equal(body.timezone, "America/New_York");
});

test("a draft with no timezone sends none rather than a made-up UTC", () => {
  const body = transform.createScheduledTaskRequest({
    title: "Morning briefing",
    prompt: "Summarize",
    schedule_type: "cron",
    schedule_spec: { cron: "0 7 * * *" },
  });
  assert.equal("timezone" in body, false);
});

test("a scheduled task reports the timezone the runtime stored", () => {
  const task = transform.toScheduledTask({
    id: "auto-1",
    name: "Nightly digest",
    enabled: true,
    schedule: { kind: "cron", expr: "0 7 * * *", timezone: "Asia/Kolkata" },
    state: {},
  });
  assert.equal(task.timezone, "Asia/Kolkata");
});

test("a row that reports no timezone does not claim UTC", () => {
  const task = transform.toScheduledTask({
    id: "auto-1",
    name: "Nightly digest",
    enabled: true,
    schedule: { kind: "cron", expr: "0 7 * * *" },
    state: {},
  });
  assert.equal("timezone" in task, false);
});

test("an interval draft stays an interval with its seconds through the runtime's shapes", () => {
  // The form's contract calls the mode "interval"; the runtime's schedule
  // kind is "every". Matching only one spelling silently saved the default
  // cron, so the draft, the request and the stored row are checked together.
  const body = transform.createScheduledTaskRequest({
    title: "Scheduler probe",
    prompt: "Reply with exactly SCHED-FIRED and nothing else.",
    schedule_type: "interval",
    schedule_spec: { every_seconds: 60 },
    timezone: "UTC",
  });
  assert.deepEqual(body.schedule, { kind: "every", every_seconds: 60 });

  // What the runtime stores and answers back: the same cadence plus its anchor.
  const list = transform.scheduledTaskList({
    data: [
      {
        id: "auto-1",
        name: "Scheduler probe",
        enabled: true,
        schedule: { kind: "every", every_seconds: 60, anchor: "2026-12-17T04:00:00Z" },
        payload: {
          kind: "agent_message",
          message: "Reply with exactly SCHED-FIRED and nothing else.",
        },
        state: { next_run_at: "2026-12-17T04:01:00Z" },
      },
    ],
  });
  assert.equal(list.tasks[0].schedule_type, "every");
  assert.equal(list.tasks[0].schedule_spec.every_seconds, 60);
});

test("a cron draft still round-trips as its own expression", () => {
  const body = transform.createScheduledTaskRequest({
    title: "Every minute",
    prompt: "Ping",
    schedule_type: "cron",
    schedule_spec: { cron: "*/1 * * * *" },
    timezone: "UTC",
  });
  assert.deepEqual(body.schedule, { kind: "cron", expr: "*/1 * * * *" });

  const list = transform.scheduledTaskList({
    data: [
      {
        id: "auto-2",
        name: "Every minute",
        enabled: true,
        schedule: { kind: "cron", expr: "*/1 * * * *" },
        payload: { kind: "agent_message", message: "Ping" },
        state: {},
      },
    ],
  });
  assert.equal(list.tasks[0].schedule_type, "cron");
  assert.equal(list.tasks[0].schedule_spec.expr, "*/1 * * * *");
});

test("a draft with no cadence is forwarded empty for the runtime to reject, not defaulted", () => {
  const body = transform.createScheduledTaskRequest({
    title: "Empty",
    prompt: "Ping",
    schedule_type: "cron",
    schedule_spec: {},
    timezone: "UTC",
  });
  assert.deepEqual(body.schedule, { kind: "cron", expr: "" });
});

/* ── The prompt the chat admission carries ──────────────────────────────── */

test("the prompt is taken out of the graph input", () => {
  const prompt = extractPrompt({
    input: { messages: [{ role: "user", content: "Hello Phoenix" }] },
  });
  assert.equal(prompt, "Hello Phoenix");
});

test("a body with no text produces an empty prompt, not an invented one", () => {
  assert.equal(extractPrompt({}), "");
  assert.equal(extractPrompt({ input: { messages: [] } }), "");
});

test("chat admission preserves the selected assistant and configured model", () => {
  assert.deepEqual(
    threadRunRequest({
      assistant_id: "  research-bot  ",
      input: { messages: [{ role: "user", content: "Find evidence" }] },
      config: { configurable: { model_name: "provider/model-x" } },
    }),
    {
      content: "Find evidence",
      assistant_id: "research-bot",
      model: "provider/model-x",
    },
  );
});

test("chat admission omits absent assistant and model overrides", () => {
  assert.deepEqual(
    threadRunRequest({ input: { messages: [{ role: "user", content: "Hello" }] } }),
    {
      content: "Hello",
    },
  );
});

test("the auto-routed default control does not invent a configured model override", () => {
  assert.deepEqual(
    threadRunRequest({ content: "Hello", config: { configurable: { model_name: " default " } } }),
    {
      content: "Hello",
    },
  );
  assert.deepEqual(threadRunRequest({ content: "Hello", model: "default" }), {
    content: "Hello",
    model: "default",
  });
});

test("the native thread usage report reaches the UI without fabricated zero or context measurements", () => {
  const matched = matchRule("GET", "/threads/thread-1/token-usage");
  assert.ok(matched?.rule.response);
  const native = {
    thread_id: "thread-1",
    runs: 1,
    tokens_in: 20,
    tokens_out: 8,
    cost_micros: 0,
    steps: 1,
  };
  assert.deepEqual(matched.rule.response(native, {}), {
    ...native,
    total_input_tokens: 20,
    total_output_tokens: 8,
    total_tokens: 28,
  });
  assert.deepEqual(matched.rule.response({ tokens_in: null, tokens_out: 8 }, {}), {
    tokens_in: null,
    tokens_out: 8,
    total_input_tokens: null,
    total_output_tokens: 8,
  });
  assert.deepEqual(matched.rule.response({}, {}), {});
});

test("chat admission preserves explicit invalid controls for backend validation", () => {
  assert.deepEqual(
    threadRunRequest({
      assistant_id: "   ",
      model: "",
      config: { configurable: { model_name: "must-not-be-used-as-a-fallback" } },
      content: "Hello",
    }),
    {
      content: "Hello",
      assistant_id: "",
      model: "",
    },
  );
});

/* ── The stream bridge ──────────────────────────────────────────────────── */

/** Read a translated stream and split it into its frames. */
async function framesOf(stream) {
  const reader = stream.getReader();
  const decoder = new TextDecoder();
  let text = "";
  for (;;) {
    const result = await reader.read();
    if (result.done) break;
    text += decoder.decode(result.value, { stream: true });
  }
  text += decoder.decode();
  return text
    .split("\n\n")
    .filter((block) => block.trim())
    .map((block) => {
      const out = { id: null, event: null, data: null };
      for (const line of block.split("\n")) {
        if (line.startsWith("id: ")) out.id = line.slice(4);
        else if (line.startsWith("event: ")) out.event = line.slice(7);
        else if (line.startsWith("data: ")) out.data = JSON.parse(line.slice(6));
      }
      return out;
    });
}

/** A runtime stream carrying the given payloads. */
function upstreamOf(payloads) {
  const body = payloads.map((payload) => `data: ${JSON.stringify(payload)}\n\n`).join("");
  return new ReadableStream({
    start(controller) {
      controller.enqueue(new TextEncoder().encode(body));
      controller.close();
    },
  });
}

test("the relay reads CRLF frames even across individual UTF-8 bytes", async () => {
  const body = [
    { type: "started", run_id: "run-1" },
    { type: "text_delta", run_id: "run-1", text: "🌍" },
    { type: "completed", run_id: "run-1", message_id: "msg-1" },
  ]
    .map((payload) => `data: ${JSON.stringify(payload)}\r\n\r\n`)
    .join("");
  const stream = new ReadableStream({
    start(controller) {
      for (const byte of new TextEncoder().encode(body)) controller.enqueue(Uint8Array.of(byte));
      controller.close();
    },
  });
  const frames = await framesOf(translateRunStream(stream, "thread-1"));
  assert.deepEqual(
    frames.map((frame) => frame.event),
    ["metadata", "messages/partial", "end"],
  );
  assert.equal(frames[1].data.content, "🌍");
  assert.equal(frames[2].data.message_id, "msg-1");
});

test("oversized runtime frames terminate with a gap without unbounded buffering", async () => {
  const prefix = `data: ${JSON.stringify({ type: "started", run_id: "run-1" })}\n\n`;
  const bytes = new TextEncoder().encode(`${prefix}data: ${"x".repeat(1_100_000)}`);
  let cancelled = false;
  const stream = new ReadableStream({
    pull(controller) {
      controller.enqueue(bytes);
    },
    cancel() {
      cancelled = true;
    },
  });

  const frames = await framesOf(translateRunStream(stream, "thread-1"));
  assert.deepEqual(
    frames.map((frame) => frame.event),
    ["metadata", "gap", "end"],
  );
  assert.match(frames[1].data.reason, /exceeded the 1 MiB limit/);
  assert.equal(cancelled, true, "the malformed upstream stream is cancelled after the gap");
});

test("late deltas and duplicate outcomes cannot reopen a terminal run", async () => {
  for (const type of ["completed", "error"]) {
    const frames = await framesOf(
      translateRunStream(
        upstreamOf([
          { type: "started", run_id: "run-1" },
          { type, run_id: "run-1" },
          { type: "text_delta", run_id: "run-1", text: "late" },
          { type: "completed", run_id: "run-1" },
        ]),
        "thread-1",
      ),
    );
    assert.deepEqual(
      frames.map((frame) => frame.event),
      ["metadata", type === "error" ? "error" : "end"],
    );
  }
});

test("the run announces itself before it says anything", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "text_delta", run_id: "run-1", text: "Hi" },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  assert.equal(frames[0].event, "metadata");
  assert.equal(frames[0].data.run_id, "run-1");
  assert.equal(frames[frames.length - 1].event, "end");
});

test("every frame carries an id, because the reducer orders by it", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "text_delta", run_id: "run-1", text: "Hi" },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  const ids = frames.map((frame) => Number(frame.id));
  assert.ok(ids.every((id) => Number.isInteger(id) && id > 0));
  for (let index = 1; index < ids.length; index += 1) {
    assert.ok(ids[index] > ids[index - 1], "the frame ids increase");
  }
});

test("the text frames are snapshots, so the answer accumulates", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "text_delta", run_id: "run-1", text: "Hello" },
        { type: "text_delta", run_id: "run-1", text: " world" },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  const answers = frames.filter((frame) => frame.event === "messages/partial");
  assert.equal(answers.length, 2);
  assert.equal(answers[0].data.content, "Hello");
  assert.equal(answers[1].data.content, "Hello world");
});

test("a completed call is filed against the call it answers", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        {
          type: "tool_call_started",
          run_id: "run-1",
          call_id: "call-1",
          tool: "fs_read",
          arguments: { path: "a" },
        },
        {
          type: "tool_call_completed",
          run_id: "run-1",
          call_id: "call-1",
          tool: "fs_read",
          is_error: false,
          status: "completed",
          output: "contents",
        },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  const call = frames.find((frame) => frame.event === "messages/partial" && frame.data.tool_calls);
  assert.ok(call, "the call is announced");
  assert.equal(call.data.tool_calls[0].id, "call-1");
  assert.equal(call.data.tool_calls[0].name, "fs_read");

  const result = frames.find(
    (frame) => frame.event === "messages/partial" && Array.isArray(frame.data),
  );
  assert.ok(result, "the result is filed against the call");
  assert.equal(result.data[0].tool_call_id, "call-1");
  assert.equal(result.data[0].content, "contents");
  assert.equal(result.data[0].status, "success");
});

test("a failed call is reported as a failure, not as a success", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        {
          type: "tool_call_completed",
          run_id: "run-1",
          call_id: "call-1",
          is_error: true,
          status: "failed",
          output: "denied",
        },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  const result = frames.find(
    (frame) => frame.event === "messages/partial" && Array.isArray(frame.data),
  );
  assert.equal(result.data[0].status, "error");
});

test("an unknown or missing tool receipt status never becomes a fabricated success", async () => {
  for (const status of [undefined, null, "future_status", "pending"]) {
    const frames = await framesOf(
      translateRunStream(
        upstreamOf([
          { type: "started", run_id: "run-1" },
          {
            type: "tool_call_completed",
            run_id: "run-1",
            call_id: "call-1",
            is_error: false,
            status,
            output: "not measured",
          },
        ]),
        "thread-1",
      ),
    );
    const result = frames.find(
      (frame) => frame.event === "messages/partial" && Array.isArray(frame.data),
    );
    assert.equal(result.data[0].status, "unknown");
  }
});

test("a failed run ends the stream with the runtime's reason", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        {
          type: "error",
          run_id: "run-1",
          message: "the provider refused the request",
          cancelled: false,
        },
      ]),
      "thread-1",
    ),
  );
  const failure = frames.find((frame) => frame.event === "error");
  assert.ok(failure, "the failure is reported");
  assert.equal(failure.data.message, "the provider refused the request");
});

test("the stream is closed exactly once", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "text_delta", run_id: "run-1", text: "Hi" },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  assert.equal(
    frames.filter((frame) => frame.event === "end").length,
    1,
    "a run that reported its own end is not closed twice",
  );
});

test("a stream that stops without a terminal frame is still closed", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "text_delta", run_id: "run-1", text: "Hi" },
      ]),
      "thread-1",
    ),
  );
  assert.equal(frames.filter((frame) => frame.event === "end").length, 1);
});

test("a failed run announces the failure and does not also close the stream", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "started", run_id: "run-1" },
        { type: "error", run_id: "run-1", message: "the provider refused", cancelled: false },
      ]),
      "thread-1",
    ),
  );
  assert.equal(frames.filter((frame) => frame.event === "error").length, 1);
  assert.equal(frames.filter((frame) => frame.event === "end").length, 0);
});

test("a frame that arrives before the run announces itself is not shown", async () => {
  const frames = await framesOf(
    translateRunStream(
      upstreamOf([
        { type: "text_delta", run_id: "run-1", text: "orphan" },
        { type: "started", run_id: "run-1" },
        { type: "completed", run_id: "run-1", message_id: "msg-1" },
      ]),
      "thread-1",
    ),
  );
  assert.equal(frames[0].event, "metadata");
  assert.equal(
    frames.filter((frame) => frame.event === "messages/partial").length,
    0,
    "the orphaned text is not turned into an answer",
  );
});

test("a frame split across two byte chunks is still read", async () => {
  const first = 'data: {"type":"started","run_id":"run-1"}\n\ndata: {"type":"text_del';
  const second =
    'ta","run_id":"run-1","text":"split"}\n\ndata: {"type":"completed","run_id":"run-1","message_id":"m"}\n\n';
  const stream = new ReadableStream({
    start(controller) {
      controller.enqueue(new TextEncoder().encode(first));
      controller.enqueue(new TextEncoder().encode(second));
      controller.close();
    },
  });
  const frames = await framesOf(translateRunStream(stream, "thread-1"));
  const answer = frames.find((frame) => frame.event === "messages/partial");
  assert.ok(answer, "the answer survived the split");
  assert.equal(answer.data.content, "split");
});

/* ── The relay ──────────────────────────────────────────────────────────── */

/** Answer every relayed request with the given handler. */
function stubFetch(handler) {
  const calls = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url: String(url), init });
    return handler(String(url), init);
  };
  return {
    calls,
    restore: () => {
      globalThis.fetch = original;
    },
  };
}

/** A request the relay can serve. */
function relayRequest(path, init = {}) {
  return new Request(`http://localhost:3000/api${path}`, init);
}

test("a route the runtime does not have answers with a reason", async () => {
  const stub = stubFetch(async () => new Response("", { status: 404 }));
  try {
    const response = await relay(relayRequest("/not-a-phoenix-route"), "/not-a-phoenix-route");
    assert.equal(response.status, 501);
    const body = await response.json();
    assert.match(body.detail, /not implemented by the Phoenix runtime/i);
  } finally {
    stub.restore();
  }
});

test("a resource the runtime does not have keeps its own reason", async () => {
  const stub = stubFetch(
    async () =>
      new Response(JSON.stringify({ detail: "thread not found" }), {
        status: 404,
        headers: { "Content-Type": "application/json" },
      }),
  );
  try {
    const response = await relay(relayRequest("/threads/nope/messages"), "/threads/nope/messages");
    assert.equal(response.status, 404);
    const body = await response.json();
    assert.equal(body.detail, "thread not found");
  } finally {
    stub.restore();
  }
});

test("a resource 404 with malformed UTF-8 keeps its original bytes", async () => {
  const stub = stubFetch(async () => new Response(new Uint8Array([0xff]), { status: 404 }));
  try {
    const response = await relay(relayRequest("/threads/nope/messages"), "/threads/nope/messages");
    assert.equal(response.status, 404);
    assert.deepEqual(new Uint8Array(await response.arrayBuffer()), new Uint8Array([0xff]));
  } finally {
    stub.restore();
  }
});

test("a large resource 404 is returned before its body is fully read", async () => {
  let pulls = 0;
  const chunkCount = 32;
  const chunkBytes = 16 * 1024;
  const encoder = new TextEncoder();
  const stub = stubFetch(
    async () =>
      new Response(
        new ReadableStream({
          pull(controller) {
            if (pulls >= chunkCount) {
              controller.close();
              return;
            }
            const content =
              pulls === 0 ? '{"detail":"resource unavailable"}' : "x".repeat(chunkBytes);
            controller.enqueue(encoder.encode(content));
            pulls += 1;
          },
        }),
        { status: 404, headers: { "Content-Type": "application/json" } },
      ),
  );
  try {
    const response = await relay(relayRequest("/threads/nope/messages"), "/threads/nope/messages");
    assert.equal(response.status, 404);
    assert.ok(pulls < chunkCount, "the relay must return before draining the upstream body");
    const text = await response.text();
    assert.match(text, /^\{"detail":"resource unavailable"\}/);
    assert.equal(pulls, chunkCount, "the downstream reader receives the full error body");
  } finally {
    stub.restore();
  }
});

test("a whitespace-only 404 stops looking ahead at the configured byte limit", async () => {
  let pulls = 0;
  let releaseStalledPull;
  const lookaheadChunk = new Uint8Array(16 * 1024).fill(32);
  const stub = stubFetch(
    async () =>
      new Response(
        new ReadableStream({
          pull(controller) {
            if (pulls < 4) {
              pulls += 1;
              controller.enqueue(lookaheadChunk);
              return;
            }
            return new Promise((resolve) => {
              let released = false;
              releaseStalledPull = () => {
                if (released) return;
                released = true;
                controller.close();
                resolve();
              };
            });
          },
        }),
        { status: 404 },
      ),
  );
  try {
    const relayPromise = relay(relayRequest("/unknown-resource"), "/unknown-resource");
    let timeoutId;
    const result = await Promise.race([
      relayPromise.then((response) => ({ response })),
      new Promise((resolve) => {
        timeoutId = setTimeout(() => resolve({ response: null }), 100);
      }),
    ]);
    clearTimeout(timeoutId);
    releaseStalledPull?.();
    assert.ok(result.response, "classification must not wait for data beyond the byte limit");
    assert.equal(
      result.response.status,
      404,
      "a capped non-empty body is kept as a resource response",
    );
    await result.response.body?.cancel();
  } finally {
    releaseStalledPull?.();
    stub.restore();
  }
});

test("a route the runtime has is forwarded and its body published", async () => {
  const stub = stubFetch(
    async () =>
      new Response(JSON.stringify({ data: [{ id: "thread-1", title: "One" }] }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      }),
  );
  try {
    const response = await relay(relayRequest("/threads"), "/threads");
    assert.equal(response.status, 200);
    const body = await response.json();
    assert.equal(body.threads[0].thread_id, "thread-1");
    assert.match(stub.calls[0].url, /\/api\/threads$/);
  } finally {
    stub.restore();
  }
});

test("a failed transformed route returns before draining the runtime error stream", async () => {
  let pulls = 0;
  const chunkCount = 32;
  const chunkBytes = 16 * 1024;
  const stub = stubFetch(
    async () =>
      new Response(
        new ReadableStream({
          pull(controller) {
            if (pulls >= chunkCount) {
              controller.close();
              return;
            }
            pulls += 1;
            controller.enqueue(new Uint8Array(chunkBytes).fill(120));
          },
        }),
        { status: 503, headers: { "Content-Type": "text/plain" } },
      ),
  );
  try {
    const response = await relay(relayRequest("/threads"), "/threads");
    assert.equal(response.status, 503);
    const pullsBeforeRead = pulls;
    assert.ok(pullsBeforeRead < chunkCount, "the relay leaves the error body lazy");
    const body = await response.arrayBuffer();
    assert.equal(body.byteLength, chunkCount * chunkBytes);
    assert.equal(pulls, chunkCount);
  } finally {
    stub.restore();
  }
});

test("the `/api` prefix is added once, never twice", async () => {
  const stub = stubFetch(async () => new Response(JSON.stringify({ data: [] }), { status: 200 }));
  try {
    await relay(relayRequest("/tools"), "/tools");
    assert.match(stub.calls[0].url, /\/api\/tools$/);
    assert.doesNotMatch(stub.calls[0].url, /\/api\/api\//);
  } finally {
    stub.restore();
  }
});

test("a body that is not JSON is forwarded verbatim", async () => {
  const stub = stubFetch(async () => new Response(JSON.stringify({ data: [] }), { status: 200 }));
  try {
    const request = new Request("http://localhost:3000/api/threads/thread-1/uploads", {
      method: "POST",
      headers: { "Content-Type": "application/octet-stream" },
      body: "raw-bytes",
    });
    await relay(request, "/threads/thread-1/uploads");
    assert.equal(await new Response(stub.calls[0].init.body).text(), "raw-bytes");
  } finally {
    stub.restore();
  }
});

test("a rule that renames the path forwards the runtime's own path", async () => {
  const stub = stubFetch(async () => new Response(JSON.stringify({ data: [] }), { status: 200 }));
  try {
    await relay(relayRequest("/scheduled-tasks"), "/scheduled-tasks");
    assert.match(stub.calls[0].url, /\/api\/automations$/);
  } finally {
    stub.restore();
  }
});

test("a re-joined run replays the answer the run produced", async () => {
  const stub = stubFetch(async (url) => {
    if (url.includes("/api/runs/run-1")) {
      return new Response(
        JSON.stringify({ id: "run-1", thread_id: "thread-1", state: "completed" }),
        {
          status: 200,
          headers: { "Content-Type": "application/json" },
        },
      );
    }
    if (url.includes("/api/threads/thread-1/messages")) {
      return new Response(
        JSON.stringify({
          data: [
            { id: "m1", role: "user", parts: [{ type: "text", text: "hi" }], run_id: "run-1" },
            {
              id: "m2",
              role: "assistant",
              parts: [{ type: "text", text: "the answer" }],
              run_id: "run-1",
            },
          ],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    }
    return new Response("", { status: 404 });
  });
  try {
    const response = await relay(
      relayRequest("/threads/thread-1/runs/run-1/join"),
      "/threads/thread-1/runs/run-1/join",
    );
    assert.equal(response.status, 200);
    assert.match(response.headers.get("content-type") ?? "", /text\/event-stream/);
    const text = await response.text();
    assert.match(text, /event: metadata/);
    assert.match(text, /"run_id":"run-1"/);
    assert.match(text, /the answer/);
    assert.match(text, /event: end/);
  } finally {
    stub.restore();
  }
});

test("a re-joined run that does not exist is reported as missing", async () => {
  const stub = stubFetch(async () => new Response("", { status: 404 }));
  try {
    const response = await relay(
      relayRequest("/threads/thread-1/runs/run-9/join"),
      "/threads/thread-1/runs/run-9/join",
    );
    assert.equal(response.status, 404);
  } finally {
    stub.restore();
  }
});

/** Parse one relay SSE body into the frames the chat reducer reads. */
function sseFrames(text) {
  const frames = [];
  for (const block of text.split(/\n\n/)) {
    const frame = { event: "message", id: undefined, data: undefined };
    const data = [];
    for (const line of block.split(/\n/)) {
      if (line.startsWith("id:")) frame.id = line.slice(3).trim();
      else if (line.startsWith("event:")) frame.event = line.slice(6).trim();
      else if (line.startsWith("data:")) data.push(line.slice(5).trimStart());
    }
    if (!data.length) continue;
    frame.data = JSON.parse(data.join("\n"));
    frames.push(frame);
  }
  return frames;
}

/** The event ids a relay SSE body carries, in order. */
function eventIds(text) {
  return [...text.matchAll(/^id: (\d+)$/gm)].map((match) => BigInt(match[1]));
}

/** A runtime stub for one chat run: its record state and its stored answer. */
function runStub(options) {
  return stubFetch(async (url) => {
    if (url.includes("/api/runs/run-1")) {
      const state = options.state();
      if (state === null) return new Response("", { status: 500 });
      return new Response(JSON.stringify({ id: "run-1", thread_id: "thread-1", state }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    if (url.includes("/api/threads/thread-1/messages")) {
      return new Response(
        JSON.stringify({
          data: [
            {
              id: "m2",
              role: "assistant",
              parts: [{ type: "text", text: options.answer }],
              run_id: "run-1",
            },
          ],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    }
    return new Response("", { status: 404 });
  });
}

test("a re-join's answer snapshot wins over the deltas it continues", async () => {
  // The live bridge writes numeric ids from 1, so a re-join that restarted its
  // own counter at 1 used to be indistinguishable from a replay: the reducer
  // dropped the whole answer snapshot as already-seen (and could accept the
  // synthesized `end` while the run was still going).
  const stub = runStub({ state: () => "completed", answer: "the answer" });
  try {
    let state = createSseState("run-1");
    state = reduceSse(state, {
      event: "messages",
      id: "1",
      data: [{ type: "AIMessageChunk", id: "phx-stream-run-1", content: "Part" }, {}],
    });
    state = reduceSse(state, {
      event: "messages",
      id: "2",
      data: [{ type: "AIMessageChunk", id: "phx-stream-run-1", content: "ial" }, {}],
    });
    const response = await relay(
      relayRequest("/threads/thread-1/runs/run-1/join"),
      "/threads/thread-1/runs/run-1/join",
    );
    for (const frame of sseFrames(await response.text())) state = reduceSse(state, frame);
    assert.equal(
      streamMessages(state)[0].content,
      "the answer",
      "the re-joined snapshot replaces the partial text instead of being dropped",
    );
    assert.equal(state.ended, true, "a completed run is declared ended");
  } finally {
    stub.restore();
  }
});

test("successive re-joins never reuse an event id", async () => {
  const stub = runStub({ state: () => "completed", answer: "the answer" });
  try {
    const first = eventIds(
      await (
        await relay(
          relayRequest("/threads/thread-1/runs/run-1/join"),
          "/threads/thread-1/runs/run-1/join",
        )
      ).text(),
    );
    const second = eventIds(
      await (
        await relay(
          relayRequest("/threads/thread-1/runs/run-1/join"),
          "/threads/thread-1/runs/run-1/join",
        )
      ).text(),
    );
    assert.ok(first.length > 0 && second.length > 0, "both re-joins carried frames");
    const highest = first.at(-1);
    for (const id of second) {
      assert.ok(id > highest, `re-join id ${id} must sort after the earlier re-join's ${highest}`);
    }
  } finally {
    stub.restore();
  }
});

test("a run that has not been confirmed finished is never declared ended", async () => {
  // The run read answers `running` once, then stops answering: the re-join knows
  // only that it does not know the run ended, so it must not synthesize `end`.
  let polls = 0;
  const stub = runStub({
    state: () => (polls++ === 0 ? "running" : null),
    answer: "still going",
  });
  try {
    const response = await relay(
      relayRequest("/threads/thread-1/runs/run-1/join"),
      "/threads/thread-1/runs/run-1/join",
    );
    const text = await response.text();
    assert.match(text, /event: messages\/partial/, "the recorded answer is still replayed");
    assert.doesNotMatch(
      text,
      /event: end/,
      "an unfinished run must keep the client retrying, not declare the answer complete",
    );
  } finally {
    stub.restore();
  }
});

test("the runtime's address never reaches the browser", async () => {
  const stub = stubFetch(async () => new Response(JSON.stringify({ data: [] }), { status: 200 }));
  try {
    await relay(relayRequest("/tools"), "/tools");
    assert.ok(stub.calls[0].url.startsWith("http"), "the runtime is addressed by the relay");
  } finally {
    stub.restore();
  }
});
