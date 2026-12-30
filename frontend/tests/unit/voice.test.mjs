import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

/*
 * Voice protocol handling (`lib/voice.ts`) against the frames the real
 * multimodal voice socket sends:
 *
 *  - `arm` is acknowledged by an `engine` frame (`capability: "wake_word"`,
 *    `status: "ready" | "not_configured"`). There is no `status`/`wake_armed`
 *    frame, and a ready engine is not a miss.
 *  - a wake is reported as `wake_transcript` or `wake_error`; both keep the
 *    server's wake session alive, so neither may disarm or release the mic.
 *
 * The session is driven without a network: the socket is a recording stub and
 * the microphone pipeline is backed by minimal browser-shaped fakes.
 */

const apiClientStub = stubUrl(`
export async function apiFetch() { throw new Error("network is not used in these tests"); }
`);
const speechStub = stubUrl(`
export async function enqueueSpeech() { throw new Error("speech is not used in these tests"); }
export function isSpeechCancellation() { return false; }
`);
const multimodalStub = stubUrl(`
export class MultimodalError extends Error {
  constructor(status, capability, message) { super(message); this.status = status; this.capability = capability; this.attempts = null; }
  formatAttempts() { return ""; }
}
export async function synthesizeSpeech() { throw new Error("speech is not used in these tests"); }
export async function transcribeUpload() { throw new Error("upload is not used in these tests"); }
`);
const preferencesStub = stubUrl(`
export async function readServerPreference() { return { ok: false }; }
export async function writeServerPreference() { return undefined; }
`);

const mod = await import(
  moduleUrl("voice", {
    stubs: {
      "./api-client": apiClientStub,
      "./speech": speechStub,
      "./multimodal": multimodalStub,
      "./preferences": preferencesStub,
    },
  })
);

/* ── Browser-shaped fakes for the microphone pipeline ─────────────────── */

const stoppedTracks = [];
const fakeStream = { getTracks: () => [{ stop: () => stoppedTracks.push("track") }] };

class FakeAudioContext {
  constructor() {
    this.sampleRate = 48000;
    this.state = "running";
    this.destination = {};
    this.audioWorklet = { addModule: async () => {} };
  }
  createMediaStreamSource() {
    return { connect() {} };
  }
  createGain() {
    return { gain: { value: 0 }, connect() {} };
  }
  resume() {
    return Promise.resolve();
  }
  close() {
    return Promise.resolve();
  }
}
class FakeAudioWorkletNode {
  constructor() {
    this.port = { onmessage: null, postMessage() {} };
  }
  connect() {}
  disconnect() {}
}

Object.defineProperty(globalThis, "navigator", {
  configurable: true,
  value: { mediaDevices: { getUserMedia: async () => fakeStream } },
});
globalThis.AudioContext = FakeAudioContext;
globalThis.AudioWorkletNode = FakeAudioWorkletNode;
if (typeof globalThis.btoa !== "function") {
  globalThis.btoa = (binary) => Buffer.from(binary, "binary").toString("base64");
}

/* ── Session harness ──────────────────────────────────────────────────── */

function newSession() {
  const events = { states: [], errors: [], finals: [], partials: [], engines: [], media: [] };
  const session = new mod.VoiceSession({
    onState: (next) => events.states.push(next),
    onError: (message) => events.errors.push(message),
    onFinalTranscript: (text, meta) => events.finals.push({ text, meta }),
    onPartialTranscript: (text, meta) => events.partials.push({ text, meta }),
    onEngine: (issue) => events.engines.push(issue),
    onMediaAccess: (access) => events.media.push(access),
  });
  const sent = [];
  session.ws = {
    readyState: 1,
    bufferedAmount: 0,
    send(raw) {
      sent.push(JSON.parse(raw));
    },
    close() {},
  };
  return { session, events, sent };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const frame = (session, message) => session.handleServerEvent(JSON.stringify(message));

/* ── Wake engine acknowledgement ─────────────────────────────────────── */

test("a ready wake engine frame starts wake capture instead of ending the session", async () => {
  const { session, events, sent } = newSession();
  session.armPhase = "awaiting";

  frame(session, {
    type: "engine",
    capability: "wake_word",
    status: "ready",
    detail: "scorer endpoint configured; no frames have flowed yet",
    threshold: 0.5,
    armed: false,
    engine: "remote_scorer",
  });
  await flush();

  assert.equal(session.state, "idle", "a ready engine is not a terminal miss");
  assert.equal(session.mode, "wake", "wake capture is engaged");
  assert.equal(session.armPhase, "awaiting_frames");
  assert.deepEqual(events.engines, [], "a ready engine is not an issue to render as an error");
  assert.equal(events.media.at(-1)?.microphone, true, "microphone access is reported");
  assert.equal(
    sent.some((m) => m.type === "disarm"),
    false,
    "the session must not be disarmed",
  );
  assert.equal(stoppedTracks.length, 0, "the microphone must not be torn down");

  // Armed is claimed only once a frame actually reached the wire.
  session.onFrame(new Float32Array(1600));
  assert.equal(session.state, "wake_armed");
  assert.ok(
    sent.some((m) => m.type === "audio"),
    "wake audio was sent",
  );
});

test("a not-configured wake engine is surfaced as an honest terminal miss", () => {
  const { session, events } = newSession();
  session.armPhase = "awaiting";

  frame(session, {
    type: "engine",
    capability: "wake_word",
    status: "not_configured",
    detail:
      "no wake-word scorer endpoint is configured; set tools.realtime_voice.wake_word_endpoint to host one",
    threshold: 0.5,
    armed: false,
    engine: "remote_scorer",
  });

  assert.equal(session.state, "engine_missing", "never a fake armed state");
  assert.match(session.reason ?? "", /wake_word not_configured/);
  assert.match(session.reason ?? "", /wake_word_endpoint/);
  assert.equal(events.engines.length, 1);
  assert.equal(events.engines[0].status, "not_configured");
  assert.equal(session.mode, "idle");
});

test("a failed stt engine frame stays a terminal miss", () => {
  const { session } = newSession();

  frame(session, {
    type: "engine",
    capability: "stt",
    status: "failed",
    detail: "every speech tier failed",
    final: true,
  });

  assert.equal(session.state, "engine_missing");
  assert.match(session.reason ?? "", /stt failed/);
});

/* ── Wake result frames ─────────────────────────────────────────────── */

test("a wake transcript is delivered as a final transcript and the session stays armed", async () => {
  const { session, events } = newSession();
  session.armPhase = "awaiting";
  frame(session, {
    type: "engine",
    capability: "wake_word",
    status: "ready",
    engine: "remote_scorer",
  });
  await flush();
  session.onFrame(new Float32Array(1600));
  assert.equal(session.state, "wake_armed");

  frame(session, {
    type: "wake_transcript",
    text: "what is the deployment status",
    language: null,
    engine: "phoenix_openai_compatible",
    tier: "T1",
    final: true,
    reason: "wake_word",
    wake_score: 0.91,
    attempts: [],
  });

  assert.deepEqual(events.finals, [
    {
      text: "what is the deployment status",
      meta: { engine: "phoenix_openai_compatible", tier: "T1" },
    },
  ]);
  assert.equal(session.state, "wake_armed", "the wake session is still armed on the server");
  assert.equal(session.mode, "wake");
  assert.equal(stoppedTracks.length, 0);
});

test("a wake error is surfaced without disarming or tearing down the mic", async () => {
  const { session, events } = newSession();
  session.armPhase = "awaiting";
  frame(session, {
    type: "engine",
    capability: "wake_word",
    status: "ready",
    engine: "remote_scorer",
  });
  await flush();
  session.onFrame(new Float32Array(1600));

  frame(session, {
    type: "wake_error",
    capability: "stt",
    status: "failed",
    detail: "every speech tier failed; see the attempt list for the walk",
    final: true,
    wake_score: 0.91,
    attempts: [],
  });

  assert.deepEqual(events.errors, ["every speech tier failed; see the attempt list for the walk"]);
  assert.equal(session.state, "wake_armed");
  assert.equal(session.mode, "wake");
  assert.equal(stoppedTracks.length, 0);
});

test("wake transcript text and attribution survive the nested source spelling", () => {
  const { session, events } = newSession();

  frame(session, {
    type: "wake_transcript",
    transcript: "nested text",
    source: { stt_engine: "local_faster_whisper_gateway", stt_tier: "T3" },
  });

  assert.equal(events.finals.length, 1);
  assert.equal(events.finals[0].text, "nested text");
  assert.deepEqual(events.finals[0].meta, { engine: "local_faster_whisper_gateway", tier: "T3" });
});
