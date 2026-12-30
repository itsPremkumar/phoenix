import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  CHUNK,
  clampStart,
  earlierLabel,
  ensureIndexVisible,
  INITIAL,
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
      fc.property(
        startArbitrary,
        fc.option(fc.nat({ max: 2000 }), { nil: null }),
        totalArbitrary,
        (start, index, total) => {
          const visible = ensureIndexVisible(start, index, total);
          expect(visible).toBeGreaterThanOrEqual(0);
          expect(visible).toBeLessThanOrEqual(total);
          if (index !== null) expect(visible).toBeLessThanOrEqual(index);
        },
      ),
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

  it("never drops a message that was visible, and never shows less than the scroller needs", async () => {
    await fc.assert(
      fc.property(stateArbitrary, inputArbitrary, (previous, input) => {
        const next = nextWindowState(previous, input);
        // The window is always clamped into the thread ...
        expect(next.start).toBeGreaterThanOrEqual(0);
        expect(next.start).toBeLessThanOrEqual(input.total);
        // ... and never hides more than the default window: the tail is always shown.
        expect(next.start).toBeLessThanOrEqual(initialStart(input.total));
        if (previous.threadId !== input.threadId) return; // a thread switch resets everything
        // Monotone: the start only moves back from what was shown, or forward to
        // the default tail window - never past either.
        expect(next.start).toBeLessThanOrEqual(Math.max(previous.start, initialStart(input.total)));
        // While the operator reads history (scrolled up, pinned, or revealing),
        // every still-existing message the previous window showed stays shown:
        // the visible set [previous.start, total) is a subset of [next.start, total).
        if (!input.scrolledUp && !previous.pinned && !input.reveal) return;
        expect(next.start).toBeLessThanOrEqual(Math.min(previous.start, input.total));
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
