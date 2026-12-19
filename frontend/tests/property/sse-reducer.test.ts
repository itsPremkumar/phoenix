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
