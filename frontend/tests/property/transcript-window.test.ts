import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  CHUNK,
  INITIAL,
  clampStart,
  earlierLabel,
  ensureIndexVisible,
  initialStart,
  nextWindowState,
  revealEarlier,
  type TranscriptWindowInput,
  type TranscriptWindowState,
} from "@/lib/transcript-window";

const totalArbitrary = fc.nat({ max: 2000 });
const threadIdArbitrary = fc.option(fc.string(), { nil: null });
const startArbitrary = fc.integer({ min: -1000, max: 3000 });

const stateArbitrary: fc.Arbitrary<TranscriptWindowState> = fc.record({
  threadId: threadIdArbitrary,
  start: fc.nat({ max: 2500 }),
  pinned: fc.boolean(),
});

const inputArbitrary: fc.Arbitrary<TranscriptWindowInput> = fc.record({
  threadId: threadIdArbitrary,
  total: totalArbitrary,
  hitIndex: fc.option(fc.nat({ max: 2000 }), { nil: null }),
  scrolledUp: fc.boolean(),
  reveal: fc.boolean(),
});

describe("transcript-window", () => {
  it("initialStart never hides more than the default window", async () => {
    await fc.assert(
      fc.property(totalArbitrary, (total) => {
        const start = initialStart(total);
        expect(start).toBeGreaterThanOrEqual(0);
        expect(start).toBeLessThanOrEqual(total);
        expect(total - start).toBeLessThanOrEqual(INITIAL);
      }),
    );
  });

  it("initialStart is monotonic in the message count", async () => {
    await fc.assert(
      fc.property(totalArbitrary, totalArbitrary, (left, right) => {
        const [small, large] = left <= right ? [left, right] : [right, left];
        expect(initialStart(small)).toBeLessThanOrEqual(initialStart(large));
      }),
    );
  });

  it("clampStart keeps the start inside the thread", async () => {
    await fc.assert(
      fc.property(startArbitrary, totalArbitrary, (start, total) => {
        const clamped = clampStart(start, total);
        expect(clamped).toBeGreaterThanOrEqual(0);
        expect(clamped).toBeLessThanOrEqual(total);
      }),
    );
  });

  it("revealEarlier is monotonic and never goes before the first message", async () => {
    await fc.assert(
      fc.property(fc.nat({ max: 5000 }), (start) => {
        const once = revealEarlier(start);
        expect(once).toBeGreaterThanOrEqual(0);
        expect(once).toBeLessThanOrEqual(start);
        expect(revealEarlier(once)).toBeLessThanOrEqual(once);
      }),
    );
  });

  it("ensureIndexVisible renders the requested hit and stays clamped", async () => {
    await fc.assert(
      fc.property(startArbitrary, fc.option(fc.nat({ max: 2000 }), { nil: null }), totalArbitrary, (start, index, total) => {
        const visible = ensureIndexVisible(start, index, total);
        expect(visible).toBeGreaterThanOrEqual(0);
        expect(visible).toBeLessThanOrEqual(total);
        if (index !== null) expect(visible).toBeLessThanOrEqual(index);
      }),
    );
  });

  it("nextWindowState keeps the window inside the thread and honors pinned/reveal", async () => {
    await fc.assert(
      fc.property(stateArbitrary, inputArbitrary, (previous, input) => {
        const next = nextWindowState(previous, input);
        expect(next.start).toBeGreaterThanOrEqual(0);
        expect(next.start).toBeLessThanOrEqual(input.total);
        // The window may show more than the default, never less.
        expect(next.start).toBeLessThanOrEqual(initialStart(input.total));
        if (input.hitIndex !== null) expect(next.start).toBeLessThanOrEqual(input.hitIndex);
        if (previous.threadId !== input.threadId) {
          expect(next.pinned).toBe(false);
        } else if (input.reveal) {
          expect(next.pinned).toBe(true);
          expect(next.start).toBeLessThanOrEqual(previous.start);
        } else if (previous.pinned) {
          expect(next.pinned).toBe(true);
          expect(next.start).toBeLessThanOrEqual(previous.start);
        }
      }),
    );
  });

  it("is idempotent for a non-reveal input, so a re-run effect cannot move the window", async () => {
    await fc.assert(
      fc.property(stateArbitrary, inputArbitrary, (previous, input) => {
        const settle = (state: TranscriptWindowState) =>
          nextWindowState(state, { ...input, reveal: false });
        const once = settle(previous);
        expect(settle(once)).toEqual(once);
      }),
    );
  });

  it("earlierLabel is shown exactly when there is earlier history", async () => {
    await fc.assert(
      fc.property(fc.nat({ max: 5000 }), (start) => {
        const label = earlierLabel(start);
        if (start <= 0) {
          expect(label).toBeNull();
        } else {
          expect(label).not.toBeNull();
          expect(label).toContain(String(Math.min(CHUNK, start)));
        }
      }),
    );
  });
});
