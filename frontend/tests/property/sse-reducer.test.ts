import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  createSseState,
  reduceSse,
  streamMessages,
  type SseFrame,
  type SseState,
} from "@/lib/sse-reducer";

const EVENT_NAMES = [
  "metadata",
  "messages",
  "messages-tuple",
  "messages/partial",
  "messages/complete",
  "values",
  "custom",
  "updates",
  "debug",
  "tasks",
  "checkpoints",
  "error",
  "end",
  "gap",
  "updates|child",
  "unrecognized",
] as const;

/**
 * Event names whose replay is deduplicated by event id. `metadata` and `gap`
 * are handled before the seen-set check, so they are excluded from the replay
 * property (they legitimately return a fresh object every time).
 */
const REPLAYABLE_EVENTS = [
  "messages",
  "messages-tuple",
  "messages/partial",
  "messages/complete",
  "values",
  "custom",
  "updates",
  "debug",
  "tasks",
  "checkpoints",
  "error",
  "end",
  "updates|child",
] as const;

const frameArbitrary: fc.Arbitrary<SseFrame> = fc.record({
  event: fc.oneof(fc.constantFrom(...EVENT_NAMES), fc.string()),
  data: fc.jsonValue(),
  id: fc.oneof(fc.string(), fc.constant(undefined)),
});

const replayableFrameArbitrary: fc.Arbitrary<SseFrame> = fc.record({
  event: fc.constantFrom(...REPLAYABLE_EVENTS),
  data: fc.jsonValue(),
  id: fc.uuid(),
});

/* ── Structured wire frames: the union of shapes the Gateway really emits ── */

const CONTROL_CHARS = /[\r\n\0]/;
const wireStringArbitrary = fc
  .string({ minLength: 1, maxLength: 40 })
  .filter((value) => !CONTROL_CHARS.test(value));
/**
 * A wire identifier, usually valid: the reducer treats a content-bearing message
 * without an id (or without a frame id) as a protocol failure, and a failed run
 * is terminal. Mostly-valid ids keep the sequences productive while the invalid
 * fifth still covers that failure path.
 */
const maybeWireStringArbitrary = fc.oneof(
  { arbitrary: wireStringArbitrary, weight: 9 },
  { arbitrary: fc.constant(undefined), weight: 1 },
);
const runIdArbitrary = fc.oneof(
  { arbitrary: fc.constant("run-1"), weight: 3 },
  { arbitrary: wireStringArbitrary, weight: 1 },
  { arbitrary: fc.constant(undefined), weight: 1 },
);
const eventIdArbitrary = maybeWireStringArbitrary;

const wireMessageArbitrary = fc.record(
  {
    type: fc.oneof(
      { arbitrary: fc.constantFrom("ai", "AIMessageChunk", "AIMessage", "assistant"), weight: 3 },
      { arbitrary: fc.constantFrom("tool", "ToolMessage", "human"), weight: 1 },
    ),
    id: maybeWireStringArbitrary,
    content: fc.oneof(fc.string(), fc.array(fc.jsonValue({ maxDepth: 2 }))),
    status: fc.oneof(
      fc.constantFrom("success", "error", "completed", "failed", "pending"),
      fc.constant(undefined),
    ),
    tool_call_id: fc.oneof(fc.string({ maxLength: 40 }), fc.constant(undefined)),
    tool_calls: fc.array(
      fc.record(
        {
          id: fc.oneof(fc.string({ maxLength: 20 }), fc.constant(undefined)),
          name: fc.string({ maxLength: 20 }),
          index: fc.oneof(fc.nat({ max: 5 }), fc.constant(undefined)),
          args: fc.jsonValue({ maxDepth: 2 }),
          function: fc.record({ name: fc.string(), arguments: fc.string() }, { requiredKeys: [] }),
        },
        { requiredKeys: [] },
      ),
      { maxLength: 2 },
    ),
    additional_kwargs: fc.dictionary(fc.string(), fc.jsonValue({ maxDepth: 2 })),
    langgraph_checkpoint_ns: fc.oneof(
      fc.constantFrom("model:1", "tools:2", "supervisor:1|worker:2"),
      fc.constant(undefined),
    ),
  },
  { requiredKeys: [] },
);

const todoPayloadArbitrary = fc.record({
  type: fc.constant("todos_updated"),
  todos: fc.array(
    fc.record(
      {
        id: fc.oneof(fc.string({ maxLength: 20 }), fc.constant(undefined)),
        content: fc.oneof(fc.string({ maxLength: 40 }), fc.constant(undefined)),
        title: fc.string({ maxLength: 40 }),
        status: fc.oneof(
          fc.constantFrom("pending", "in_progress", "completed", "cancelled", "bogus"),
          fc.constant(undefined),
        ),
        index: fc.oneof(fc.nat({ max: 10 }), fc.constant(undefined)),
      },
      { requiredKeys: [] },
    ),
    { maxLength: 4 },
  ),
  progress: fc.record(
    {
      total: fc.nat(),
      completed: fc.nat(),
      in_progress: fc.nat(),
      pending: fc.nat(),
      cancelled: fc.nat(),
      settled: fc.nat(),
    },
    { requiredKeys: [] },
  ),
  reported: fc.oneof(fc.nat(), fc.constant(undefined)),
  truncated: fc.boolean(),
});

const taskPayloadArbitrary = fc.record(
  {
    type: fc.constantFrom(
      "task_started",
      "task_running",
      "task_completed",
      "task_failed",
      "task_cancelled",
      "task_timed_out",
      "task_unrecognized",
    ),
    task_id: fc.oneof(fc.string({ maxLength: 20 }), fc.constant(undefined)),
    description: fc.string({ maxLength: 40 }),
    model_name: fc.string({ maxLength: 20 }),
    message_text: fc.oneof(fc.string({ maxLength: 40 }), fc.jsonValue({ maxDepth: 1 })),
    message_index: fc.oneof(fc.nat({ max: 5 }), fc.constant(undefined)),
    total_messages: fc.oneof(fc.nat({ max: 5 }), fc.constant(undefined)),
    usage: fc.oneof(
      fc.jsonValue({ maxDepth: 1 }),
      fc.record(
        { input_tokens: fc.nat(), output_tokens: fc.nat(), total_tokens: fc.nat() },
        { requiredKeys: [] },
      ),
    ),
    error: fc.string({ maxLength: 40 }),
    parent_id: fc.oneof(fc.string({ maxLength: 20 }), fc.constant(undefined)),
    depth: fc.oneof(fc.nat({ max: 70 }), fc.constant(undefined)),
    agent_name: fc.string({ maxLength: 20 }),
  },
  { requiredKeys: [] },
);

const metadataFrameArbitrary = fc.record({
  event: fc.constant("metadata"),
  data: fc.record(
    { run_id: fc.oneof(runIdArbitrary, fc.constant(undefined)) },
    { requiredKeys: [] },
  ),
  id: eventIdArbitrary,
});

const messageTupleFrameArbitrary = fc.record({
  event: fc.constantFrom("messages", "messages-tuple"),
  data: fc.tuple(
    wireMessageArbitrary,
    fc.record(
      {
        langgraph_checkpoint_ns: fc.oneof(
          fc.constantFrom("model:1", "tools:2", "supervisor:1|worker:2"),
          fc.constant(undefined),
        ),
      },
      { requiredKeys: [] },
    ),
  ),
  id: eventIdArbitrary,
});

const messageSnapshotFrameArbitrary = fc.record({
  event: fc.constantFrom("messages/partial", "messages/complete"),
  data: fc.oneof(fc.array(wireMessageArbitrary, { maxLength: 3 }), wireMessageArbitrary),
  id: eventIdArbitrary,
});

const valuesFrameArbitrary = fc.record({
  event: fc.constant("values"),
  data: fc.record({
    messages: fc.array(wireMessageArbitrary, { maxLength: 3 }),
    __interrupt__: fc.oneof(
      { arbitrary: fc.constant(undefined), weight: 9 },
      { arbitrary: fc.jsonValue({ maxDepth: 1 }), weight: 1 },
    ),
  }),
  id: eventIdArbitrary,
});

const customFrameArbitrary = fc.record({
  event: fc.constant("custom"),
  data: fc.oneof(
    todoPayloadArbitrary,
    taskPayloadArbitrary,
    fc.dictionary(fc.string(), fc.jsonValue({ maxDepth: 2 })),
  ),
  id: eventIdArbitrary,
});

const channelFrameArbitrary = fc.record({
  event: fc.constantFrom("updates", "debug", "tasks", "checkpoints"),
  data: fc.jsonValue({ maxDepth: 2 }),
  id: eventIdArbitrary,
});

const controlFrameArbitrary = fc.record({
  event: fc.constantFrom("gap", "end", "error"),
  data: fc.oneof(
    fc.jsonValue({ maxDepth: 2 }),
    fc.record(
      {
        code: fc.string(),
        error_code: fc.string(),
        message: fc.string(),
        detail: fc.string(),
        correlation_id: fc.string(),
        event_id: fc.string(),
      },
      { requiredKeys: [] },
    ),
  ),
  id: eventIdArbitrary,
});

const subgraphFrameArbitrary = fc.record({
  event: fc.constantFrom("updates|child", "messages|child", "custom|child"),
  data: fc.jsonValue({ maxDepth: 2 }),
  id: eventIdArbitrary,
});

/** A message frame the reducer must accept: valid ids, ai-typed chunk. */
const wellFormedMessageFrameArbitrary: fc.Arbitrary<SseFrame> = fc
  .record({
    event: fc.constantFrom("messages", "messages-tuple"),
    messageId: wireStringArbitrary,
    eventId: wireStringArbitrary,
    chunk: fc.string({ maxLength: 20 }),
    snapshot: fc.boolean(),
  })
  .map(
    ({ event, messageId, eventId, chunk, snapshot }): SseFrame => ({
      event,
      id: eventId,
      data: [
        { type: snapshot ? "AIMessage" : "AIMessageChunk", id: messageId, content: chunk },
        { langgraph_checkpoint_ns: "model:1" },
      ],
    }),
  );

const structuredFrameArbitrary: fc.Arbitrary<SseFrame> = fc.oneof(
  { arbitrary: wellFormedMessageFrameArbitrary, weight: 3 },
  metadataFrameArbitrary,
  messageTupleFrameArbitrary,
  messageSnapshotFrameArbitrary,
  valuesFrameArbitrary,
  customFrameArbitrary,
  channelFrameArbitrary,
  controlFrameArbitrary,
  subgraphFrameArbitrary,
);

/** Known event names carrying a payload of the wrong shape. */
const malformedFrameArbitrary: fc.Arbitrary<SseFrame> = fc.record({
  event: fc.constantFrom(...EVENT_NAMES),
  data: fc.jsonValue({ maxDepth: 3 }),
  id: fc.oneof(fc.string(), fc.constant(undefined)),
});

/** Arbitrary garbage objects, including unknown event names. */
const garbageFrameArbitrary: fc.Arbitrary<SseFrame> = fc.record({
  event: fc.string(),
  data: fc.jsonValue({ maxDepth: 3 }),
  id: fc.oneof(fc.string(), fc.constant(undefined)),
});

const anyFrameArbitrary: fc.Arbitrary<SseFrame> = fc.oneof(
  { arbitrary: structuredFrameArbitrary, weight: 3 },
  { arbitrary: malformedFrameArbitrary, weight: 1 },
  { arbitrary: garbageFrameArbitrary, weight: 1 },
);

function fold(frames: readonly SseFrame[], initial: SseState = createSseState()): SseState {
  return frames.reduce((state, frame) => reduceSse(state, frame), initial);
}

/** Structural invariants every reachable state must satisfy. */
function expectWellFormed(state: SseState): void {
  expect(state.pending.length).toBeLessThanOrEqual(1024);
  expect(state.tasks.length).toBeLessThanOrEqual(128);
  expect(state.todos.items.length).toBeLessThanOrEqual(200);
  expect(state.lastEventId === undefined || typeof state.lastEventId === "string").toBe(true);

  for (const message of state.messages.values()) {
    expect(typeof message.id).toBe("string");
    expect(message.id.length).toBeGreaterThan(0);
    expect(typeof message.content).toBe("string");
    expect(typeof message.runId).toBe("string");
    if (state.runId !== undefined) expect(message.runId).toBe(state.runId);
    for (const call of message.toolCalls ?? []) {
      expect(typeof call.id).toBe("string");
      expect(call.id.length).toBeGreaterThan(0);
    }
  }

  for (const frame of Object.values(state.channels)) {
    if (frame === undefined) continue;
    expect(typeof frame.event).toBe("string");
    expect(typeof frame.truncated).toBe("boolean");
  }

  const visible = streamMessages(state);
  const ids = visible.map((message) => message.id);
  expect(new Set(ids).size).toBe(ids.length);
  for (const message of visible) {
    expect(typeof message.id).toBe("string");
    expect(typeof message.runId).toBe("string");
    expect(typeof message.content).toBe("string");
  }
}

describe("sse-reducer", () => {
  it("never throws for any frame sequence and keeps the state well-formed", async () => {
    await fc.assert(
      fc.property(fc.array(frameArbitrary, { maxLength: 25 }), (frames) => {
        expectWellFormed(fold(frames));
      }),
    );
  });

  it("never drops a known message for any frame sequence", async () => {
    await fc.assert(
      fc.property(
        runIdArbitrary,
        fc.array(anyFrameArbitrary, { maxLength: 30 }),
        (initialRunId, frames) => {
          let state = createSseState(initialRunId);
          for (const frame of frames) {
            const keysBefore = new Set(state.messages.keys());
            const idsBefore = new Set([...state.messages.values()].map((message) => message.id));
            const visibleBefore = new Set(streamMessages(state).map((message) => message.id));
            // A throw fails the property, and fast-check shrinks to the frame that threw.
            state = reduceSse(state, frame);
            // Identity is preserved: nothing already known silently disappears.
            for (const key of keysBefore) expect(state.messages.has(key)).toBe(true);
            const idsAfter = new Set([...state.messages.values()].map((message) => message.id));
            for (const id of idsBefore) expect(idsAfter.has(id)).toBe(true);
            const visibleAfter = new Set(streamMessages(state).map((message) => message.id));
            for (const id of visibleBefore) expect(visibleAfter.has(id)).toBe(true);
          }
          expectWellFormed(state);
        },
      ),
    );
  });

  it("is deterministic: the same frames produce the same transcript", async () => {
    await fc.assert(
      fc.property(fc.array(frameArbitrary, { maxLength: 20 }), (frames) => {
        expect(streamMessages(fold(frames))).toEqual(streamMessages(fold(frames)));
      }),
    );
  });

  it("treats a failure as terminal: no later frame can change the state", async () => {
    await fc.assert(
      fc.property(fc.array(frameArbitrary, { maxLength: 15 }), frameArbitrary, (frames, extra) => {
        const state = fold(frames);
        if (!state.failure) return;
        expect(reduceSse(state, extra)).toBe(state);
      }),
    );
  });

  it("converges when the same identified frames are replayed", async () => {
    await fc.assert(
      fc.property(fc.array(replayableFrameArbitrary, { maxLength: 15 }), (frames) => {
        const initial = createSseState("run-1");
        const first = fold(frames, initial);
        const replayed = fold(frames, first);
        expect(replayed).toBe(first);
        expect(streamMessages(replayed)).toEqual(streamMessages(first));
      }),
    );
  });

  it("keeps one message per wire id while its parts stream in", async () => {
    const messageIdArbitrary = fc
      .string({ minLength: 1, maxLength: 32 })
      .filter((value) => !/[\r\n\0]/.test(value));
    await fc.assert(
      fc.property(
        messageIdArbitrary,
        fc.array(fc.string({ minLength: 1, maxLength: 20 }), { maxLength: 10 }),
        (messageId, chunks) => {
          const frames = chunks.map(
            (chunk, index): SseFrame => ({
              event: "messages",
              id: String(index + 1),
              data: [
                { type: "AIMessageChunk", id: messageId, content: chunk },
                { langgraph_checkpoint_ns: "model:task-1" },
              ],
            }),
          );
          const visible = streamMessages(fold(frames, createSseState("run-1")));
          if (chunks.length === 0) {
            expect(visible).toHaveLength(0);
            return;
          }
          expect(visible).toHaveLength(1);
          expect(visible[0]?.id).toBe(messageId);
          expect(visible[0]?.content).toBe(chunks.join(""));
        },
      ),
    );
  });
});
