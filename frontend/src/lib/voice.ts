import { apiFetch } from "./api-client";
import { text } from "./api-envelope";
import type { CapabilitiesReport } from "./multimodal";
import { MultimodalError, synthesizeSpeech } from "./multimodal";
import { enqueueSpeech, isSpeechCancellation } from "./speech";

/**
 * Pure parsing of GET /api/multimodal/capabilities → boolean flags.
 * Honest defaults: nothing is claimed available unless the observed matrix says so
 * (`enabled` comes from the nested `voice.enabled` block; stt/tts require at least
 * one row with status `available`).
 */

/** GET /api/multimodal/capabilities — honest: returns enabled=false when voice is off or unreachable. */

/** POST /api/multimodal/stt with a recorded audio blob. Returns transcript text. */

// ---------------------------------------------------------------------------
// Speaker autoplay preference (SurrealDB-backed via /api/preferences/voice.autoplay;
// consumed by autoplaySpeak for replies created after page load — history is never
// replayed). Default OFF: absent preference ⇔ disabled.
// ---------------------------------------------------------------------------

import { readServerPreference, writeServerPreference } from "./preferences";

const AUTOPLAY_PREF_NS = "voice.autoplay";
let cachedAutoplayEnabled = false;
let autoplayHydrated = false;

async function hydrateAutoplayEnabled(): Promise<boolean> {
  autoplayHydrated = true;
  const result = await readServerPreference<{ enabled?: boolean }>(AUTOPLAY_PREF_NS);
  // Unreadable preference is not "off"; keep the current value.
  if (!result.ok) return cachedAutoplayEnabled;
  cachedAutoplayEnabled = result.value?.enabled === true;
  return cachedAutoplayEnabled;
}

export function readAutoplayEnabled(): boolean {
  if (!autoplayHydrated && typeof window !== "undefined") {
    autoplayHydrated = true;
    void hydrateAutoplayEnabled();
  }
  return cachedAutoplayEnabled;
}

export function writeAutoplayEnabled(enabled: boolean): Promise<boolean> {
  const previous = cachedAutoplayEnabled;
  cachedAutoplayEnabled = enabled;
  autoplayHydrated = true;
  return writeServerPreference(AUTOPLAY_PREF_NS, { enabled }, () => {
    cachedAutoplayEnabled = previous;
  }).then(
    () => true,
    () => false,
  );
}

// ---------------------------------------------------------------------------
// TTS playback + the tts.autoplay consumer. `speak()` performs one honest
// playback; `autoplaySpeak()` is THE gate that may invoke it after an
// assistant reply completes — and it never runs without an explicit enable.
// ---------------------------------------------------------------------------

/** Human-readable playback failure; a MultimodalError keeps its attempt chain. */
export function speakErrorMessage(err: unknown): string {
  if (err instanceof MultimodalError) {
    const attempts = err.attempts ?? [];
    return attempts.length > 0 ? `${err.message} — ${err.formatAttempts()}` : err.message;
  }
  return err instanceof Error ? err.message : String(err);
}

/** Same per-request cap the per-message speaker uses (MessageItem): 4000 chars. */
const MAX_SPEECH_CHARS = 4000;

type AudioContextConstructor = new (options?: AudioContextOptions) => AudioContext;

let speakerContext: AudioContext | null = null;

function speakerAccessError(detail?: unknown): Error {
  const suffix = detail instanceof Error && detail.message ? ` (${detail.message})` : "";
  return new Error(
    `Speaker playback is blocked. Click the voice or speaker control once, then retry.${suffix}`,
  );
}

function microphoneAccessMessage(error: unknown): string {
  const name =
    typeof DOMException !== "undefined" && error instanceof DOMException ? error.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") {
    return "Microphone access is blocked. Allow microphone access for this site in your browser, then click the mic again.";
  }
  if (name === "NotFoundError" || name === "DevicesNotFoundError") {
    return "No microphone was found. Connect or select an input device, then click the mic again.";
  }
  if (name === "NotReadableError" || name === "TrackStartError") {
    return "The microphone is unavailable or being used by another application. Close competing apps and retry.";
  }
  const detail = error instanceof Error && error.message ? ` (${error.message})` : "";
  return `Microphone access is unavailable${detail}.`;
}

function audioContextConstructor(): AudioContextConstructor | null {
  const scope = globalThis as typeof globalThis & { webkitAudioContext?: AudioContextConstructor };
  return scope.AudioContext ?? scope.webkitAudioContext ?? null;
}

async function ensureSpeakerContext(): Promise<AudioContext> {
  const Constructor = audioContextConstructor();
  if (!Constructor) throw speakerAccessError(new Error("Web Audio is unavailable in this browser"));
  if (!speakerContext || speakerContext.state === "closed") {
    speakerContext = new Constructor({ latencyHint: "interactive" });
  }
  if (speakerContext.state !== "running") {
    try {
      await speakerContext.resume();
    } catch (error) {
      throw speakerAccessError(error);
    }
  }
  if (speakerContext.state !== "running") throw speakerAccessError();
  return speakerContext;
}

/** Unlock the browser's default speaker output from an explicit user gesture. */
export async function primeSpeakerPlayback(): Promise<void> {
  const context = await ensureSpeakerContext();
  const source = context.createBufferSource();
  const buffer = context.createBuffer(1, 1, context.sampleRate);
  source.buffer = buffer;
  source.connect(context.destination);
  source.onended = () => {
    try {
      source.disconnect();
    } catch {
      // Already detached.
    }
  };
  source.start(0);
}

export interface SpeakOptions {
  signal?: AbortSignal;
}

/**
 * One-shot local TTS playback through the shared Web Audio output. Resolves when
 * decoded audio finishes; rejects honestly on synthesis, decoding, cancellation,
 * or blocked-output failures. The same context is primed by the user's mic,
 * real-time, or speaker-button gesture before automatic playback begins.
 */
export async function speak(text: string, options: SpeakOptions = {}): Promise<void> {
  const speech = text.slice(0, MAX_SPEECH_CHARS);
  if (!speech.trim()) throw new MultimodalError(400, "tts", "nothing to speak");
  if (options.signal?.aborted) throw abortError();
  // Called before synthesis so a direct speaker-button click still qualifies as
  // user activation. Later automatic turns reuse this already-running context.
  await ensureSpeakerContext();
  const { blob } = await synthesizeSpeech(speech, options.signal ? { signal: options.signal } : {});
  if (options.signal?.aborted) throw abortError();
  const playbackContext = await ensureSpeakerContext();

  let audioBuffer: AudioBuffer;
  try {
    audioBuffer = await playbackContext.decodeAudioData(await blob.arrayBuffer());
  } catch (error) {
    throw new MultimodalError(
      503,
      "tts",
      `the browser could not decode local speech audio: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
  if (options.signal?.aborted) throw abortError();

  const source = playbackContext.createBufferSource();
  source.buffer = audioBuffer;
  source.connect(playbackContext.destination);
  let settled = false;
  let cleaned = false;
  let rejectPlayback: ((error: unknown) => void) | null = null;
  const cleanup = () => {
    if (cleaned) return;
    cleaned = true;
    source.onended = null;
    try {
      source.disconnect();
    } catch {
      // Already detached.
    }
    notifyVoicePlayback(false);
  };
  const abort = () => {
    if (settled) return;
    settled = true;
    try {
      source.stop();
    } catch {
      // The source may already have ended.
    }
    cleanup();
    rejectPlayback?.(abortError());
  };
  options.signal?.addEventListener("abort", abort, { once: true });
  notifyVoicePlayback(true);
  try {
    await new Promise<void>((resolve, reject) => {
      rejectPlayback = reject;
      source.onended = () => {
        if (settled) return;
        settled = true;
        resolve();
      };
      try {
        source.start(0);
      } catch (error) {
        settled = true;
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    });
  } finally {
    options.signal?.removeEventListener("abort", abort);
    if (!settled) settled = true;
    cleanup();
  }
}

function abortError(): Error {
  if (typeof DOMException !== "undefined")
    return new DOMException("Speech playback cancelled", "AbortError");
  const error = new Error("Speech playback cancelled");
  error.name = "AbortError";
  return error;
}

export interface AutoplaySpeakHooks {
  /** Playback implementation; tests inject a stub — the default is the real `speak`. */
  speak?: (text: string) => Promise<void>;
  /** Visible, non-blocking disclosure for a playback failure (e.g. the chat `flash`). */
  onFailure?: (message: string) => void;
}

/**
 * THE consumer of the autoplay preference (documented intent:
 * `if (readAutoplayEnabled()) speak(assistantReply)`).
 *
 * Default OFF: unless autoplay is explicitly enabled, the speak implementation
 * is NEVER invoked — nothing is ever hardcoded on. Resolves true only when
 * playback completed; false when autoplay is off or playback failed. A failure
 * is always handed to `onFailure` for visible disclosure — never swallowed
 * silently. This function never rejects.
 */
export async function autoplaySpeak(
  text: string,
  hooks: AutoplaySpeakHooks = {},
): Promise<boolean> {
  if (!readAutoplayEnabled()) return false;
  try {
    if (hooks.speak) await hooks.speak(text);
    else await enqueueSpeech(text, { player: (value, signal) => speak(value, { signal }) });
    return true;
  } catch (err) {
    if (!isSpeechCancellation(err)) hooks.onFailure?.(speakErrorMessage(err));
    return false;
  }
}

export interface VoiceTranscriptMeta {
  engine: string | null;
  tier: string | null;
}

/** Pure protocol classification shared by the session and offline tests. */
function classifyVoiceTranscriptEvent(
  message: Record<string, unknown>,
): "partial" | "final" | null {
  const type = typeof message["type"] === "string" ? message["type"] : "";
  if (
    [
      "transcript_partial",
      "partial_transcript",
      "interim",
      "interim_transcript",
      "transcript_delta",
      "partial",
    ].includes(type)
  )
    return "partial";
  if (["transcript", "final_transcript", "transcript_final"].includes(type)) {
    const finalValue = message["final"];
    const isFinalValue = message["is_final"];
    const partialValue = message["partial"];
    const explicitlyPartial =
      finalValue === false ||
      finalValue === 0 ||
      finalValue === "false" ||
      isFinalValue === false ||
      isFinalValue === 0 ||
      isFinalValue === "false" ||
      partialValue === true ||
      partialValue === 1 ||
      partialValue === "true";
    return explicitlyPartial ? "partial" : "final";
  }
  return null;
}

// ---------------------------------------------------------------------------
// State machine: idle → wake_armed/listening → processing → speaking, with
// honest terminal states. Pure & fully unit-tested (voice.test.mjs).
// ---------------------------------------------------------------------------

export type VoiceState =
  | "idle"
  | "wake_armed"
  | "listening"
  | "processing"
  | "speaking"
  | "engine_missing"
  | "auth_failed"
  | "ws_closed";

/** User-facing phase. `thinking` covers STT/agent work while a hands-free turn is paused. */
export type VoicePhase = "idle" | "waiting" | "listening" | "thinking" | "speaking";

export type VoiceEvent =
  | { type: "arm_ok" }
  | { type: "disarm" }
  | { type: "listen_start" }
  | { type: "listen_stop" }
  | { type: "transcript" }
  | { type: "transcript_failed" }
  | { type: "conversation_start" }
  | { type: "conversation_pause" }
  | { type: "conversation_resume" }
  | { type: "conversation_stop" }
  | { type: "conversation_transcript" }
  | { type: "conversation_play" }
  | { type: "conversation_play_end" }
  | { type: "play" }
  | { type: "play_end" }
  | { type: "engine_missing"; detail?: string }
  | { type: "auth_failed"; detail?: string }
  | { type: "ws_closed"; reason?: string }
  | { type: "reset" };

/** Keep the socket and its reconnect mailbox finite even on a slow server. */
const MAX_VOICE_SOCKET_BUFFERED_BYTES = 256 * 1024;
const MAX_VOICE_OUTBOX_MESSAGES = 128;
/** Legacy-safe upper bound when the server does not advertise a frame size. */
const VOICE_AUDIO_BATCH_MS = 100;
const DEFAULT_VOICE_FRAME_MS = 20;

const INITIAL_VOICE_STATE: VoiceState = "idle";

export function isTerminalVoiceState(state: VoiceState): boolean {
  return state === "engine_missing" || state === "auth_failed" || state === "ws_closed";
}

/**
 * Pure transition function. Terminal states absorb every event except `reset`
 * (explicit user recovery); payloads (`reason`/`detail`) are carried by the
 * session, never by the state string itself.
 */
function voiceReducer(state: VoiceState, event: VoiceEvent): VoiceState {
  if (event.type === "reset") return "idle";
  if (isTerminalVoiceState(state)) return state;
  switch (event.type) {
    case "arm_ok":
      return state === "idle" ? "wake_armed" : state;
    case "disarm":
      return state === "wake_armed" || state === "listening" ? "idle" : state;
    case "listen_start":
      return state === "idle" || state === "wake_armed" ? "listening" : state;
    case "listen_stop":
      return state === "listening" ? "processing" : state;
    case "conversation_start":
      return state === "idle" || state === "wake_armed" ? "listening" : state;
    case "conversation_pause":
      return state === "listening" ? "processing" : state;
    case "conversation_resume":
      return state === "processing" || state === "idle" ? "listening" : state;
    case "conversation_stop":
      return state === "idle" ||
        state === "wake_armed" ||
        state === "listening" ||
        state === "processing" ||
        state === "speaking"
        ? "idle"
        : state;
    case "conversation_transcript":
      return state === "listening" || state === "processing" ? "processing" : state;
    case "conversation_play":
      return state === "processing" ? "speaking" : state;
    case "conversation_play_end":
      return state === "speaking" ? "processing" : state;
    case "transcript":
    case "transcript_failed":
      return state === "processing" ? "idle" : state;
    case "play":
      // Ordinary autoplay never hijacks an armed/capturing/processing session.
      return state === "idle" ? "speaking" : state;
    case "play_end":
      return state === "speaking" ? "idle" : state;
    case "engine_missing":
      return "engine_missing";
    case "auth_failed":
      return "auth_failed";
    case "ws_closed":
      return "ws_closed";
    default:
      return state;
  }
}

// ---------------------------------------------------------------------------
// Frame encoding (pure; unit-tested in Node where no browser APIs exist).
// ---------------------------------------------------------------------------

const TARGET_SAMPLE_RATE = 16000;

/** Float32 [-1,1] → Int16 PCM. Non-finite samples become silence; values clamp. */
function floatToPcm16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length);
  for (const [i, value] of samples.entries()) {
    const clamped = Number.isFinite(value) ? Math.max(-1, Math.min(1, value)) : 0;
    out[i] = Math.round(clamped < 0 ? clamped * 32768 : clamped * 32767);
  }
  return out;
}

/**
 * Box-filtered decimation to a requested mono rate (AudioContext rates are
 * typically 44.1/48 kHz). Identity at the target; refuses to silently upsample.
 */
function downsampleToRate(
  samples: Float32Array,
  sourceRate: number,
  targetRate: number,
): Float32Array {
  if (!Number.isFinite(sourceRate) || sourceRate <= 0) {
    throw new Error(`invalid source sample rate: ${sourceRate}`);
  }
  if (!Number.isFinite(targetRate) || targetRate <= 0) {
    throw new Error(`invalid target sample rate: ${targetRate}`);
  }
  if (samples.length === 0) return new Float32Array(0);
  if (sourceRate === targetRate) return samples;
  if (sourceRate < targetRate) {
    const outLength = Math.ceil((samples.length * targetRate) / sourceRate);
    const out = new Float32Array(outLength);
    for (let i = 0; i < outLength; i += 1) {
      const position = (i * sourceRate) / targetRate;
      const left = Math.floor(position);
      const right = Math.min(left + 1, samples.length - 1);
      const fraction = position - left;
      const leftSample = samples[left] ?? 0;
      const rightSample = samples[right] ?? leftSample;
      out[i] = leftSample * (1 - fraction) + rightSample * fraction;
    }
    return out;
  }
  const ratio = sourceRate / targetRate;
  const outLength = Math.floor(samples.length / ratio);
  const out = new Float32Array(outLength);
  for (let i = 0; i < outLength; i += 1) {
    const start = Math.floor(i * ratio);
    const end = Math.min(Math.floor((i + 1) * ratio), samples.length);
    let sum = 0;
    let count = 0;
    for (let j = start; j < end; j += 1) {
      sum += samples[j] ?? 0;
      count += 1;
    }
    out[i] = count > 0 ? sum / count : 0;
  }
  return out;
}

/** Backwards-compatible 16 kHz helper used by the legacy wake scorer. */
function downsampleTo16k(samples: Float32Array, sourceRate: number): Float32Array {
  if (Number.isFinite(sourceRate) && sourceRate > 0 && sourceRate < TARGET_SAMPLE_RATE) {
    throw new Error(
      `source sample rate ${sourceRate} < ${TARGET_SAMPLE_RATE}; upsampling is not supported`,
    );
  }
  return downsampleToRate(samples, sourceRate, TARGET_SAMPLE_RATE);
}

/** Int16 PCM → base64 for the WebSocket wire format (LE bytes). */
function pcm16ToBase64(pcm: Int16Array): string {
  const bytes = new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength);
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const chunk = bytes.subarray(i, i + chunkSize);
    for (const byte of chunk) {
      binary += String.fromCharCode(byte);
    }
  }
  if (typeof btoa !== "function") throw new Error("base64 encoder unavailable in this environment");
  return btoa(binary);
}

/**
 * AudioWorklet processor source (loaded from a blob URL inside `startMic`).
 * Forwards mono Float32 frames to the main thread; browser APIs only ever run
 * inside session methods, never at module evaluation.
 */
const WORKLET_SOURCE = `
class AlphaPcmCaptureProcessor extends AudioWorkletProcessor {
  process(inputs) {
    const input = inputs[0];
    const channel = input && input.length > 0 ? input[0] : null;
    if (channel && channel.length > 0) {
      this.port.postMessage(channel.slice());
    }
    return true;
  }
}
registerProcessor("alpha-pcm-capture", AlphaPcmCaptureProcessor);
`;

function concatFloat32(chunks: Float32Array[]): Float32Array {
  let total = 0;
  for (const chunk of chunks) total += chunk.length;
  const out = new Float32Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}

async function voiceWsUrl(signal: AbortSignal): Promise<string> {
  if (typeof window === "undefined") throw new Error("Voice requires a browser session");
  // The HTTP relay carries the operator credential; the browser receives only
  // a short-lived, one-use ticket and the selected runtime's real socket URL.
  const response = await apiFetch("/api/multimodal/voice/session", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ origin: window.location.origin }),
    signal: AbortSignal.any([signal, AbortSignal.timeout(10000)]),
  });
  if (!response.ok) throw new Error(`Voice session authorization failed (HTTP ${response.status})`);
  const body = await response.json();
  if (!body || typeof body.websocket_url !== "string")
    throw new Error("Voice session returned no WebSocket address");
  let url: URL;
  try {
    url = new URL(body.websocket_url);
  } catch {
    throw new Error("Voice session returned an invalid WebSocket address");
  }
  const tickets = url.searchParams.getAll("ticket");
  const ticket = tickets[0] ?? "";
  if (
    !["ws:", "wss:"].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.hash ||
    url.pathname !== "/api/multimodal/voice" ||
    tickets.length !== 1 ||
    !/^[a-f0-9]{64}$/.test(ticket) ||
    (window.location.protocol === "https:" && url.protocol !== "wss:")
  ) {
    throw new Error("Voice session returned an invalid WebSocket address");
  }
  return url.href;
}

/**
 * The runtime sends `{type: "capabilities", data: report}`. Older frames may
 * carry the report at the top level; unwrap both so the UI never receives an
 * envelope it would mistake for an empty capability set.
 */
function capabilitiesReportFromFrame(message: Record<string, unknown>): CapabilitiesReport {
  const data = message["data"];
  return (data && typeof data === "object" && !Array.isArray(data)
    ? data
    : message) as unknown as CapabilitiesReport;
}

// ---------------------------------------------------------------------------
// VoiceSession: WebSocket + microphone bridge driving the reducer.
// ---------------------------------------------------------------------------

export interface VoiceSessionHandlers {
  onState?: (state: VoiceState, previous: VoiceState) => void;
  onPhase?: (phase: VoicePhase, previous: VoicePhase) => void;
  onCapabilities?: (report: CapabilitiesReport) => void;
  onScore?: (score: number, threshold: number) => void;
  onWake?: (score: number, threshold: number, engine: string | null) => void;
  /** Interim server transcript; safe to replace repeatedly while listening. */
  onPartialTranscript?: (text: string, meta: VoiceTranscriptMeta) => void;
  /** Final transcript for push-to-talk, wake, and hands-free modes. */
  onTranscript?: (text: string, meta: VoiceTranscriptMeta) => void;
  /** Explicit final-only alias for hosts that also consume legacy PTT callbacks. */
  onFinalTranscript?: (text: string, meta: VoiceTranscriptMeta) => void;
  onEngine?: (issue: { capability: string; status: string; detail: string }) => void;
  onMediaAccess?: (access: { microphone?: boolean; speaker?: boolean }) => void;
  onError?: (message: string) => void;
}

export class VoiceSession {
  private readonly handlers: VoiceSessionHandlers;
  private ws: WebSocket | null = null;
  private connectRequest: AbortController | null = null;
  private connectGeneration = 0;
  private outbox: Array<{ raw: string; droppable: boolean }> = [];
  private stateValue: VoiceState = INITIAL_VOICE_STATE;
  private reasonValue: string | null = null;
  private modeValue: "idle" | "ptt" | "wake" | "conversation" = "idle";
  private armPhase: "idle" | "awaiting" | "awaiting_frames" = "idle";
  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private node: AudioWorkletNode | null = null;
  private pttChunks: Float32Array[] = [];
  private pttSamples = 0;
  private batchChunks: Float32Array[] = [];
  private batchSamples = 0;
  private conversationChunks: Float32Array[] = [];
  private conversationSamples = 0;
  private streamSampleRate = TARGET_SAMPLE_RATE;
  private streamFrameMs = DEFAULT_VOICE_FRAME_MS;
  private streamMaxFrameBytes = 65_536;
  private conversationPaused = false;
  private conversationTurnPending = false;
  private conversationUtteranceId: number | null = null;
  private suppressStaleConversationEvents = false;
  private droppedAudioFrames = 0;
  private outboxOverflowReported = false;
  /**
   * Bounds the WebSocket handshake.
   *
   * Without it a stalled upgrade (a busy runtime, a proxy that black-holes the
   * port) left the UI on "checking voice engines…" forever with no reason to
   * show and no socket to retry: `connect()` short-circuits on a non-null
   * `ws`, so even Reset re-attached to the dead handle. A bounded attempt
   * reports the failure and leaves a clean socket for the next try.
   */
  private connectTimer: ReturnType<typeof setTimeout> | null = null;
  private static readonly CONNECT_TIMEOUT_MS = 8_000;
  /**
   * The narrow slice of this session the module-level playback registry needs.
   * Registered instead of the session itself so the registry never aliases
   * `this` outside the instance.
   */
  private readonly playbackRegistration: VoicePlaybackRegistration = {
    started: () => this.playbackStarted(),
    finished: () => this.playbackFinished(),
  };

  constructor(handlers: VoiceSessionHandlers = {}) {
    this.handlers = handlers;
    activePlayback = this.playbackRegistration;
  }

  get state(): VoiceState {
    return this.stateValue;
  }

  get reason(): string | null {
    return this.reasonValue;
  }

  get mode(): "idle" | "ptt" | "wake" | "conversation" {
    return this.modeValue;
  }

  get conversationActive(): boolean {
    return this.modeValue === "conversation";
  }

  get isConversationPaused(): boolean {
    return this.conversationPaused;
  }

  get phase(): VoicePhase {
    if (this.stateValue === "speaking") return "speaking";
    if (this.stateValue === "processing") return "thinking";
    if (this.stateValue === "listening") return "listening";
    if (this.modeValue === "conversation") return this.conversationPaused ? "thinking" : "waiting";
    return "idle";
  }

  // -- WebSocket ------------------------------------------------------------

  connect(): void {
    if (this.ws || this.connectRequest) return;
    const generation = ++this.connectGeneration;
    const request = new AbortController();
    this.connectRequest = request;
    void voiceWsUrl(request.signal)
      .then((url) => {
        if (this.connectGeneration !== generation || request.signal.aborted) return;
        this.openSocket(url);
      })
      .catch((error) => {
        if (this.connectGeneration === generation && !request.signal.aborted) {
          this.dispatch({
            type: "ws_closed",
            reason: error instanceof Error ? error.message : "Voice session failed",
          });
        }
      })
      .finally(() => {
        if (this.connectRequest === request) this.connectRequest = null;
      });
  }

  private openSocket(url: string): void {
    let ws: WebSocket;
    try {
      ws = new WebSocket(url);
    } catch {
      this.dispatch({ type: "ws_closed", reason: "Voice WebSocket could not be created" });
      return;
    }
    this.ws = ws;
    this.clearConnectTimer();
    this.connectTimer = setTimeout(() => {
      if (this.ws !== ws) return;
      this.ws = null;
      try {
        ws.close();
      } catch {
        // Already gone; the dispatch below is the observable outcome.
      }
      this.dispatch({ type: "ws_closed", reason: "connection timed out" });
    }, VoiceSession.CONNECT_TIMEOUT_MS);
    ws.onopen = () => {
      if (this.ws !== ws) return;
      this.clearConnectTimer();
      const queued = this.outbox.splice(0);
      // Control messages are ordered before audio. If the socket is already
      // congested, stale audio is discarded rather than allowed to grow an
      // unbounded mailbox.
      const controls = queued.filter((item) => !item.droppable);
      const audio = queued.filter((item) => item.droppable);
      for (const item of [...controls, ...audio]) {
        if (item.droppable && this.socketBufferedAmount() >= MAX_VOICE_SOCKET_BUFFERED_BYTES) {
          this.noteDroppedAudio();
          continue;
        }
        try {
          ws.send(item.raw);
        } catch {
          this.dispatch({ type: "ws_closed", reason: "WebSocket send failed" });
          return;
        }
      }
    };
    ws.onmessage = (event) => {
      if (this.ws === ws) this.handleServerEvent(String(event.data));
    };
    ws.onerror = () => {
      // onclose carries the code; nothing honest to add here.
    };
    ws.onclose = (event) => {
      if (this.ws !== ws) return;
      this.ws = null;
      this.clearConnectTimer();
      this.outbox = [];
      this.teardownMic();
      this.modeValue = "idle";
      this.armPhase = "idle";
      this.conversationPaused = false;
      this.conversationTurnPending = false;
      this.conversationUtteranceId = null;
      this.suppressStaleConversationEvents = true;
      if (event.code === 4401 || event.code === 4403) {
        this.dispatch({ type: "auth_failed", detail: `WebSocket closed (${event.code})` });
      } else {
        this.dispatch({ type: "ws_closed", reason: `WebSocket closed (${event.code})` });
      }
    };
  }

  close(): void {
    this.connectGeneration++;
    this.connectRequest?.abort();
    this.connectRequest = null;
    this.clearConnectTimer();
    const ws = this.ws;
    if (this.modeValue === "conversation" && ws && this.isSocketOpen()) {
      try {
        ws.send(JSON.stringify({ type: "conversation_stop" }));
      } catch {
        // Socket is already gone; close below remains the cleanup boundary.
      }
    }
    this.ws = null;
    this.outbox = [];
    if (ws) {
      ws.onopen = null;
      ws.onmessage = null;
      ws.onerror = null;
      ws.onclose = null;
      try {
        ws.close();
      } catch {
        // Socket already gone — nothing to release.
      }
    }
    this.teardownMic();
    this.modeValue = "idle";
    this.armPhase = "idle";
    this.conversationPaused = false;
    this.conversationTurnPending = false;
    this.conversationUtteranceId = null;
    this.suppressStaleConversationEvents = false;
    if (activePlayback === this.playbackRegistration) activePlayback = null;
  }

  /** Terminal-state recovery: back to idle + a fresh connection. */
  reset(): void {
    this.connectGeneration++;
    this.connectRequest?.abort();
    this.connectRequest = null;
    this.teardownMic();
    this.modeValue = "idle";
    this.armPhase = "idle";
    this.conversationPaused = false;
    this.conversationTurnPending = false;
    this.conversationUtteranceId = null;
    this.suppressStaleConversationEvents = false;
    this.outbox = [];
    this.droppedAudioFrames = 0;
    this.outboxOverflowReported = false;
    // Drop the old handle first. `connect()` refuses to dial while `ws` is
    // non-null, so resetting a session whose handshake never completed used to
    // keep the same dead socket and report nothing.
    const stale = this.ws;
    this.ws = null;
    this.clearConnectTimer();
    if (stale) {
      stale.onopen = null;
      stale.onmessage = null;
      stale.onerror = null;
      stale.onclose = null;
      try {
        stale.close();
      } catch {
        // Already gone.
      }
    }
    this.dispatch({ type: "reset" });
    this.connect();
  }

  private clearConnectTimer(): void {
    if (this.connectTimer !== null) {
      clearTimeout(this.connectTimer);
      this.connectTimer = null;
    }
  }

  /** SPEAKING-state hooks for playback driven outside the session (autoplay `speak`). */
  private dispatchPlaybackEvent(conversationType: "conversation_play" | "conversation_play_end", defaultType: "play" | "play_end"): void {
    this.dispatch(
      this.modeValue === "conversation" ? { type: conversationType } : { type: defaultType },
    );
  }

  playbackStarted(): void {
    this.dispatchPlaybackEvent("conversation_play", "play");
  }

  playbackFinished(): void {
    this.dispatchPlaybackEvent("conversation_play_end", "play_end");
  }

  // -- Wake word ------------------------------------------------------------

  async arm(): Promise<boolean> {
    if (isTerminalVoiceState(this.stateValue) || this.stateValue !== "idle") return false;
    try {
      await primeSpeakerPlayback();
      this.handlers.onMediaAccess?.({ speaker: true });
    } catch (error) {
      this.handlers.onError?.(error instanceof Error ? error.message : String(error));
      return false;
    }
    this.armPhase = "awaiting";
    this.send({ type: "arm" });
    return true;
  }

  disarm(): void {
    if (isTerminalVoiceState(this.stateValue)) return;
    if (this.modeValue === "conversation") {
      this.stopConversation();
      return;
    }
    this.send({ type: "disarm" });
    this.armPhase = "idle";
    this.modeValue = "idle";
    this.teardownMic();
    this.dispatch({ type: "disarm" });
  }

  private failArm(err: unknown): void {
    this.send({ type: "disarm" }); // the server may hold an armed session — clean it up
    this.armPhase = "idle";
    this.modeValue = "idle";
    this.teardownMic();
    this.handlers.onError?.(microphoneAccessMessage(err));
  }

  /**
   * Wake capture after the server confirmed a ready wake engine.
   *
   * The arm acknowledgement is an `engine` frame (`capability: "wake_word"`,
   * `status: "ready"`), not a `status` frame: the server never claims
   * `wake_armed` itself. `arm_ok` is dispatched by the first audio frame that
   * actually reaches the wire (see `onFrame`), so the UI never shows an armed
   * state the server has not received audio for.
   */
  private beginWakeCapture(): void {
    this.armPhase = "awaiting_frames";
    this.modeValue = "wake";
    this.startMic()
      .then(() => {
        if (this.modeValue !== "wake" || this.armPhase !== "awaiting_frames") this.teardownMic();
        else this.handlers.onMediaAccess?.({ microphone: true });
      })
      .catch((err: unknown) => this.failArm(err));
  }

  // -- Push-to-talk ---------------------------------------------------------

  async startPushToTalk(): Promise<void> {
    if (isTerminalVoiceState(this.stateValue)) return;
    if (this.modeValue === "wake") {
      this.handlers.onError?.("disarm the wake word before push-to-talk");
      return;
    }
    if (this.modeValue === "ptt" || this.stateValue !== "idle") return;
    this.modeValue = "ptt";
    this.pttChunks = [];
    this.pttSamples = 0;
    try {
      await primeSpeakerPlayback();
      this.handlers.onMediaAccess?.({ speaker: true });
      await this.startMic();
      this.handlers.onMediaAccess?.({ microphone: true });
    } catch (err) {
      this.modeValue = "idle";
      const detail = err instanceof Error ? err.message : String(err);
      this.handlers.onError?.(
        detail.startsWith("Speaker playback") ? detail : microphoneAccessMessage(err),
      );
      return;
    }
    if (this.modeValue !== "ptt") {
      // Disarmed/closed while the permission prompt was open — don't keep the mic hot.
      this.teardownMic();
      return;
    }
    this.dispatch({ type: "listen_start" });
  }

  async stopPushToTalk(): Promise<void> {
    if (this.modeValue !== "ptt") return;
    this.modeValue = "idle";
    const chunks = this.pttChunks;
    this.pttChunks = [];
    this.pttSamples = 0;
    const rate = this.ctx ? this.ctx.sampleRate : TARGET_SAMPLE_RATE;
    this.teardownMic();
    this.dispatch({ type: "listen_stop" });
    if (chunks.length === 0) {
      this.dispatch({ type: "transcript_failed" });
      this.handlers.onError?.("no audio captured (microphone produced no frames)");
      return;
    }
    const pcm = floatToPcm16(downsampleToRate(concatFloat32(chunks), rate, this.streamSampleRate));
    if (pcm.length === 0) {
      this.dispatch({ type: "transcript_failed" });
      this.handlers.onError?.("no audio captured (capture encoded to zero samples)");
      return;
    }
    this.send({ type: "transcribe", data: pcm16ToBase64(pcm) });
  }

  // -- Hands-free conversation ---------------------------------------------

  /**
   * Start a local, hands-free capture session. The Gateway performs endpointing
   * and STT; this method only owns PCM capture and the WebSocket protocol.
   */
  async startConversation(): Promise<boolean> {
    if (
      isTerminalVoiceState(this.stateValue) ||
      this.modeValue !== "idle" ||
      this.stateValue !== "idle" ||
      this.armPhase !== "idle"
    )
      return false;
    this.modeValue = "conversation";
    this.conversationPaused = false;
    this.conversationTurnPending = false;
    this.conversationUtteranceId = null;
    this.suppressStaleConversationEvents = false;
    this.conversationChunks = [];
    this.conversationSamples = 0;
    try {
      await primeSpeakerPlayback();
      this.handlers.onMediaAccess?.({ speaker: true });
    } catch (error) {
      this.modeValue = "idle";
      this.conversationPaused = false;
      this.handlers.onError?.(error instanceof Error ? error.message : String(error));
      return false;
    }
    this.send({
      type: "conversation_start",
      format: "pcm16",
      sample_rate: this.streamSampleRate,
      frame_ms: this.streamFrameMs,
      channels: 1,
    });
    if (isTerminalVoiceState(this.stateValue)) {
      this.modeValue = "idle";
      return false;
    }
    try {
      await this.startMic();
      this.handlers.onMediaAccess?.({ microphone: true });
    } catch (err) {
      this.modeValue = "idle";
      this.conversationPaused = false;
      this.send({ type: "conversation_stop" });
      this.handlers.onError?.(microphoneAccessMessage(err));
      return false;
    }
    if (
      this.modeValue !== "conversation" ||
      this.conversationPaused ||
      isTerminalVoiceState(this.stateValue)
    ) {
      this.teardownMic();
      if (isTerminalVoiceState(this.stateValue)) this.modeValue = "idle";
      return false;
    }
    this.dispatch({ type: "conversation_start" });
    return true;
  }

  /** Stop hands-free capture and release every microphone resource. */
  stopConversation(): void {
    if (this.modeValue !== "conversation") return;
    this.modeValue = "idle";
    this.conversationPaused = false;
    this.conversationTurnPending = false;
    this.conversationUtteranceId = null;
    this.suppressStaleConversationEvents = true;
    this.send({ type: "conversation_stop" });
    this.teardownMic();
    this.dispatch({ type: "conversation_stop" });
  }

  /** Pause only the mic while a final transcript is being answered. */
  pauseConversation(): void {
    if (this.modeValue !== "conversation" || this.conversationPaused) return;
    this.conversationPaused = true;
    this.send({ type: "conversation_stop" });
    this.teardownMic();
    this.dispatch({ type: "conversation_pause" });
  }

  /** Resume the same hands-free session after a response has been spoken. */
  async resumeConversation(): Promise<boolean> {
    if (
      this.modeValue !== "conversation" ||
      !this.conversationPaused ||
      isTerminalVoiceState(this.stateValue)
    )
      return false;
    this.conversationPaused = false;
    this.conversationTurnPending = false;
    this.conversationUtteranceId = null;
    this.suppressStaleConversationEvents = false;
    this.conversationChunks = [];
    this.conversationSamples = 0;
    this.send({
      type: "conversation_start",
      format: "pcm16",
      sample_rate: this.streamSampleRate,
      frame_ms: this.streamFrameMs,
      channels: 1,
    });
    try {
      await this.startMic();
      this.handlers.onMediaAccess?.({ microphone: true });
    } catch (err) {
      this.conversationPaused = true;
      this.send({ type: "conversation_stop" });
      this.handlers.onError?.(microphoneAccessMessage(err));
      return false;
    }
    if (this.modeValue !== "conversation" || isTerminalVoiceState(this.stateValue)) {
      this.teardownMic();
      if (isTerminalVoiceState(this.stateValue)) this.modeValue = "idle";
      return false;
    }
    this.dispatch({ type: "conversation_resume" });
    return true;
  }

  // -- Microphone pipeline --------------------------------------------------

  private async startMic(): Promise<void> {
    if (this.ctx) return;
    if (
      typeof navigator === "undefined" ||
      !navigator.mediaDevices ||
      !navigator.mediaDevices.getUserMedia
    ) {
      throw new Error("getUserMedia is unavailable in this browser");
    }
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
    });
    let ctx: AudioContext | null = null;
    let node: AudioWorkletNode | null = null;
    try {
      ctx = new AudioContext();
      const moduleUrl = URL.createObjectURL(
        new Blob([WORKLET_SOURCE], { type: "application/javascript" }),
      );
      try {
        await ctx.audioWorklet.addModule(moduleUrl);
      } finally {
        URL.revokeObjectURL(moduleUrl);
      }
      const source = ctx.createMediaStreamSource(stream);
      node = new AudioWorkletNode(ctx, "alpha-pcm-capture");
      node.port.onmessage = (event: MessageEvent) => this.onFrame(event.data);
      // Zero-gain tail: keeps the worklet pulled without monitoring the mic.
      const mute = ctx.createGain();
      mute.gain.value = 0;
      source.connect(node);
      node.connect(mute);
      mute.connect(ctx.destination);
      if (ctx.state === "suspended") await ctx.resume();
      this.ctx = ctx;
      this.stream = stream;
      this.node = node;
    } catch (err) {
      if (node) {
        node.port.onmessage = null;
        try {
          node.disconnect();
        } catch {
          // Graph may not have been connected yet.
        }
      }
      if (ctx) await ctx.close().catch(() => undefined);
      for (const track of stream.getTracks()) track.stop();
      throw err;
    }
  }

  private teardownMic(): void {
    if (this.node) {
      this.node.port.onmessage = null;
      try {
        this.node.disconnect();
      } catch {
        // Graph already torn down.
      }
    }
    this.node = null;
    if (this.stream) {
      for (const track of this.stream.getTracks()) track.stop();
    }
    this.stream = null;
    if (this.ctx) {
      const ctx = this.ctx;
      this.ctx = null;
      ctx.close().catch(() => undefined);
    }
    this.pttChunks = [];
    this.pttSamples = 0;
    this.batchChunks = [];
    this.batchSamples = 0;
    this.conversationChunks = [];
    this.conversationSamples = 0;
  }

  private onFrame(data: unknown): void {
    if (!(data instanceof Float32Array) || data.length === 0) return;
    if (this.modeValue === "ptt") {
      this.pttChunks.push(data);
      this.pttSamples += data.length;
      const maxPttSamples = Math.floor((this.ctx ? this.ctx.sampleRate : TARGET_SAMPLE_RATE) * 60);
      let dropped = false;
      while (this.pttSamples > maxPttSamples && this.pttChunks.length > 0) {
        const removed = this.pttChunks.shift();
        this.pttSamples -= removed?.length ?? 0;
        dropped = true;
      }
      if (dropped)
        this.handlers.onError?.("push-to-talk audio exceeded 60 seconds; oldest audio was dropped");
      return;
    }
    if (this.modeValue === "wake") {
      this.batchChunks.push(data);
      this.batchSamples += data.length;
      const rate = this.ctx ? this.ctx.sampleRate : TARGET_SAMPLE_RATE;
      const firstArmFrame = this.armPhase === "awaiting_frames";
      // ~100 ms frames → the server's 50-frame window ≈ 5 s of audio.
      if (firstArmFrame || this.batchSamples >= Math.floor(rate / 10)) {
        this.flushWakeBatch(rate);
      }
      if (firstArmFrame) {
        // wake_armed is claimed only after a frame actually reached the wire.
        this.armPhase = "idle";
        this.dispatch({ type: "arm_ok" });
      }
      return;
    }
    if (this.modeValue === "conversation" && !this.conversationPaused) {
      this.conversationChunks.push(data);
      this.conversationSamples += data.length;
      const rate = this.ctx ? this.ctx.sampleRate : TARGET_SAMPLE_RATE;
      const frameMs = Math.min(this.streamFrameMs, VOICE_AUDIO_BATCH_MS);
      const byteLimitSamples = Math.max(
        1,
        Math.floor((this.streamMaxFrameBytes * rate) / (2 * this.streamSampleRate)),
      );
      const batchSamples = Math.max(
        1,
        Math.min(Math.floor((rate * frameMs) / 1000), byteLimitSamples),
      );
      // Keep only a short, bounded PCM batch. The server does endpointing;
      // the browser does not accumulate an entire utterance in memory.
      if (this.conversationSamples >= batchSamples || this.conversationSamples > rate * 2) {
        this.flushConversationBatch(rate);
      }
    }
  }

  private flushConversationBatch(rate: number): void {
    const chunks = this.conversationChunks;
    this.conversationChunks = [];
    this.conversationSamples = 0;
    if (chunks.length === 0) return;
    const pcm = floatToPcm16(downsampleToRate(concatFloat32(chunks), rate, this.streamSampleRate));
    if (pcm.length === 0) return;
    this.send({ type: "audio", data: pcm16ToBase64(pcm) }, true);
  }

  private flushWakeBatch(rate: number): void {
    const chunks = this.batchChunks;
    this.batchChunks = [];
    this.batchSamples = 0;
    if (chunks.length === 0) return;
    // WakeWordSession is the legacy fixed-16 kHz scorer; conversation/PTT use
    // the server-advertised rate, but wake frames must retain their contract.
    const pcm = floatToPcm16(downsampleTo16k(concatFloat32(chunks), rate));
    if (pcm.length === 0) return;
    this.send({ type: "audio", data: pcm16ToBase64(pcm) });
  }

  // -- Server events --------------------------------------------------------

  private socketBufferedAmount(): number {
    const amount =
      this.ws && typeof this.ws.bufferedAmount === "number" ? this.ws.bufferedAmount : 0;
    return Number.isFinite(amount) && amount > 0 ? amount : 0;
  }

  private noteDroppedAudio(): void {
    this.droppedAudioFrames += 1;
    if (this.droppedAudioFrames === 1 || this.droppedAudioFrames % 50 === 0) {
      this.handlers.onError?.("voice audio is falling behind; stale audio frames were dropped");
    }
  }

  private isSocketOpen(): boolean {
    if (!this.ws) return false;
    const open = typeof WebSocket !== "undefined" ? WebSocket.OPEN : 1;
    return this.ws.readyState === open;
  }

  private enqueueOutbox(item: { raw: string; droppable: boolean }): void {
    if (this.outbox.length >= MAX_VOICE_OUTBOX_MESSAGES) {
      const audioIndex = this.outbox.findIndex((queued) => queued.droppable);
      if (audioIndex >= 0) {
        this.outbox.splice(audioIndex, 1);
        this.noteDroppedAudio();
      } else {
        // Control messages are few and ordered. Refuse a new control rather
        // than allowing a reconnect loop to grow memory forever.
        this.outbox.shift();
        if (!this.outboxOverflowReported) {
          this.outboxOverflowReported = true;
          this.handlers.onError?.(
            "voice control mailbox is full; reconnecting with a fresh session",
          );
        }
      }
    }
    this.outbox.push(item);
  }

  private send(message: Record<string, unknown>, droppable = false): void {
    const raw = JSON.stringify(message);
    if (this.isSocketOpen()) {
      if (droppable && this.socketBufferedAmount() >= MAX_VOICE_SOCKET_BUFFERED_BYTES) {
        this.noteDroppedAudio();
        return;
      }
      try {
        this.ws?.send(raw);
      } catch {
        const failed = this.ws;
        this.ws = null;
        this.enqueueOutbox({ raw, droppable });
        this.teardownMic();
        this.modeValue = "idle";
        this.conversationPaused = false;
        this.conversationTurnPending = false;
        this.dispatch({ type: "ws_closed", reason: "WebSocket send failed" });
        try {
          failed?.close();
        } catch {
          // Socket already gone.
        }
      }
      return;
    }
    this.enqueueOutbox({ raw, droppable });
    this.connect();
  }

  private dispatch(event: VoiceEvent): void {
    const previous = this.stateValue;
    const previousPhase = this.phase;
    const next = voiceReducer(previous, event);
    if (event.type === "reset") {
      this.reasonValue = null;
      this.stateValue = next;
      this.handlers.onState?.(next, previous);
      this.handlers.onPhase?.(this.phase, previousPhase);
      return;
    }
    if (event.type === "conversation_start" || event.type === "conversation_resume") {
      this.conversationTurnPending = false;
    }
    if (isTerminalVoiceState(next)) {
      // Authorization failures have no socket.onclose callback, and a timed-out
      // socket is already stale. Every terminal path must release capture itself.
      this.connectGeneration++;
      this.connectRequest?.abort();
      this.connectRequest = null;
      this.clearConnectTimer();
      const failed = this.ws;
      this.ws = null;
      if (failed) {
        failed.onopen = null;
        failed.onmessage = null;
        failed.onerror = null;
        failed.onclose = null;
        try {
          failed.close();
        } catch {
          /* Already gone. */
        }
      }
      this.teardownMic();
      this.outbox = [];
      this.modeValue = "idle";
      this.armPhase = "idle";
      this.conversationPaused = false;
      this.conversationTurnPending = false;
      this.conversationUtteranceId = null;
      this.suppressStaleConversationEvents = true;
    }
    if (next === previous && this.phase === previousPhase) return; // terminal states absorb; payloads never resurrect a state
    if (event.type === "ws_closed") this.reasonValue = event.reason ?? null;
    else if (event.type === "engine_missing" || event.type === "auth_failed")
      this.reasonValue = event.detail ?? null;
    this.stateValue = next;
    this.handlers.onState?.(next, previous);
    this.handlers.onPhase?.(this.phase, previousPhase);
  }

  private utteranceId(message: Record<string, unknown>): number | null {
    const value = message["utterance_id"] ?? message["utteranceId"];
    const parsed =
      typeof value === "number"
        ? value
        : typeof value === "string" && /^\d+$/.test(value)
          ? Number(value)
          : NaN;
    return Number.isSafeInteger(parsed) && parsed >= 0 ? parsed : null;
  }

  private acceptUtterance(message: Record<string, unknown>): boolean {
    if (this.modeValue !== "conversation") return true;
    const id = this.utteranceId(message);
    if (id === null) return true;
    if (this.conversationUtteranceId !== null && id < this.conversationUtteranceId) return false;
    this.conversationUtteranceId = id;
    return true;
  }

  private applyStreamingConfig(report: unknown): void {
    if (!report || typeof report !== "object") return;
    const voice = (report as Record<string, unknown>)["voice"];
    if (!voice || typeof voice !== "object") return;
    const streaming = (voice as Record<string, unknown>)["streaming"];
    if (!streaming || typeof streaming !== "object") return;
    const values = streaming as Record<string, unknown>;
    const sampleRate = Number(values["sample_rate"]);
    if ([8000, 16000, 32000, 48000].includes(sampleRate)) this.streamSampleRate = sampleRate;
    const frameMs = Number(values["frame_ms"]);
    if ([10, 20, 30].includes(frameMs)) this.streamFrameMs = frameMs;
    const maxFrameBytes = Number(values["max_frame_bytes"]);
    if (Number.isSafeInteger(maxFrameBytes) && maxFrameBytes >= 64)
      this.streamMaxFrameBytes = maxFrameBytes;
  }

  private emitFinalTranscript(text: string, meta: VoiceTranscriptMeta): void {
    if (this.handlers.onFinalTranscript) this.handlers.onFinalTranscript(text, meta);
    else this.handlers.onTranscript?.(text, meta);
  }

  /** The transcript text under any of the spellings the runtime has used. */
  private transcriptText(message: Record<string, unknown>): string {
    return typeof message["text"] === "string"
      ? message["text"]
      : typeof message["transcript"] === "string"
        ? message["transcript"]
        : typeof message["delta"] === "string"
          ? message["delta"]
          : typeof message["partial_text"] === "string"
            ? message["partial_text"]
            : typeof message["partial"] === "string"
              ? message["partial"]
              : "";
  }

  /** The engine/tier attribution, read from the flat or nested `source` block. */
  private transcriptMeta(message: Record<string, unknown>): VoiceTranscriptMeta {
    const source =
      message["source"] && typeof message["source"] === "object"
        ? (message["source"] as Record<string, unknown>)
        : {};
    const engineValue = message["engine"] ?? source["engine"] ?? source["stt_engine"] ?? null;
    const tierValue = message["tier"] ?? source["tier"] ?? source["stt_tier"] ?? null;
    return {
      engine: engineValue == null ? null : text(engineValue),
      tier: tierValue == null ? null : text(tierValue),
    };
  }

  private handleServerEvent(raw: string): void {
    let msg: Record<string, unknown>;
    try {
      const parsed: unknown = JSON.parse(raw);
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed))
        throw new Error("not an object");
      msg = parsed as Record<string, unknown>;
    } catch {
      this.handlers.onError?.("server sent a malformed voice event");
      return;
    }
    const type = typeof msg["type"] === "string" ? msg["type"] : "";
    switch (type) {
      case "capabilities": {
        const report = capabilitiesReportFromFrame(msg);
        this.applyStreamingConfig(report);
        this.handlers.onCapabilities?.(report);
        return;
      }
      case "status": {
        const state = typeof msg["state"] === "string" ? msg["state"] : "";
        const event = typeof msg["event"] === "string" ? msg["event"] : "";
        if (state === "listening") {
          const sampleRate = Number(msg["sample_rate"]);
          const frameMs = Number(msg["frame_ms"]);
          if ([8000, 16000, 32000, 48000].includes(sampleRate)) this.streamSampleRate = sampleRate;
          if ([10, 20, 30].includes(frameMs)) this.streamFrameMs = frameMs;
        }
        if (
          this.modeValue === "conversation" &&
          (event === "conversation_started" ||
            event === "started" ||
            event === "ready" ||
            state === "speech_started" ||
            state === "listening") &&
          !this.conversationPaused &&
          !this.conversationTurnPending
        ) {
          // The acknowledgement is informational; capture is already local.
          // Dispatching here keeps the UI honest if a server reports readiness
          // after a reconnect without requiring a second mic permission prompt.
          this.dispatch({ type: "conversation_resume" });
        } else if (event === "conversation_stopped" || event === "stopped") {
          if (this.modeValue === "conversation" && this.conversationPaused) {
            this.dispatch({ type: "conversation_pause" });
          }
        } else if (event === "processing" || state === "processing") {
          if (this.modeValue === "conversation") this.pauseConversation();
        } else if (event === "disarmed") {
          this.armPhase = "idle";
          if (this.modeValue === "wake") {
            this.modeValue = "idle";
            this.teardownMic();
          }
          this.dispatch({ type: "disarm" });
        }
        // pong: informational only.
        return;
      }
      case "conversation_started": {
        if (this.modeValue === "conversation" && !this.conversationPaused)
          this.dispatch({ type: "conversation_resume" });
        return;
      }
      case "conversation_stopped": {
        if (this.modeValue === "conversation" && this.conversationPaused)
          this.dispatch({ type: "conversation_pause" });
        return;
      }
      case "score":
        this.handlers.onScore?.(Number(msg["score"] || 0), Number(msg["threshold"] || 0));
        return;
      case "wake":
        this.handlers.onWake?.(
          Number(msg["score"] || 0),
          Number(msg["threshold"] || 0),
          msg["engine"] == null ? null : text(msg["engine"]),
        );
        return;
      case "transcript_partial":
      case "partial_transcript":
      case "interim":
      case "interim_transcript":
      case "transcript_delta":
      case "partial": {
        if (this.suppressStaleConversationEvents && this.utteranceId(msg) !== null) return;
        if (
          this.modeValue === "conversation" &&
          (this.conversationPaused || this.conversationTurnPending)
        )
          return;
        if (!this.acceptUtterance(msg)) return;
        this.handlers.onPartialTranscript?.(this.transcriptText(msg), this.transcriptMeta(msg));
        return;
      }
      case "transcript":
      case "final_transcript":
      case "transcript_final": {
        if (this.suppressStaleConversationEvents && this.utteranceId(msg) !== null) return;
        if (!this.acceptUtterance(msg)) return;
        const transcript = this.transcriptText(msg);
        const meta = this.transcriptMeta(msg);
        const isFinal = classifyVoiceTranscriptEvent(msg) === "final";
        if (!isFinal) {
          this.handlers.onPartialTranscript?.(transcript, meta);
          return;
        }
        if (this.modeValue === "conversation") {
          // A final event pauses capture before notifying the host. The host
          // owns the normal chat run; this session must not start a second run.
          if (this.conversationTurnPending) return;
          this.conversationTurnPending = true;
          this.pauseConversation();
          if (!transcript.trim()) {
            this.conversationTurnPending = false;
            this.handlers.onError?.("voice transcript was empty");
            void this.resumeConversation();
            return;
          }
          this.emitFinalTranscript(transcript, meta);
          this.dispatch({ type: "conversation_transcript" });
        } else {
          this.emitFinalTranscript(transcript, meta);
          this.dispatch({ type: "transcript" });
        }
        return;
      }
      case "wake_transcript": {
        // The wake word fired and the retained window was transcribed. Deliver
        // it like any final transcript; the wake session stays armed on the
        // server, so nothing here disarms or releases the microphone.
        if (!this.acceptUtterance(msg)) return;
        this.emitFinalTranscript(this.transcriptText(msg), this.transcriptMeta(msg));
        this.dispatch({ type: "transcript" });
        return;
      }
      case "wake_error": {
        // The wake fired but transcription failed. Surface the server's own
        // detail and stay armed: the scorer is healthy, the STT tier is not.
        const detail =
          typeof msg["detail"] === "string" && msg["detail"]
            ? msg["detail"]
            : "wake transcription failed";
        this.handlers.onError?.(detail);
        this.dispatch({ type: "transcript_failed" });
        return;
      }
      case "engine": {
        const capability = typeof msg["capability"] === "string" ? msg["capability"] : "";
        const status = typeof msg["status"] === "string" ? msg["status"] : "";
        const detail = typeof msg["detail"] === "string" ? msg["detail"] : "";
        if (capability === "wake_word" && status === "ready") {
          // The arm acknowledgement. The server reports a ready wake engine
          // here (there is no `status`/`wake_armed` frame), so this frame must
          // start capture, not end the session. It is not an issue either:
          // `onEngine` drives the UI's error line, and a ready engine would
          // print its own detail as an error.
          if (
            this.armPhase === "awaiting" &&
            this.modeValue === "idle" &&
            !isTerminalVoiceState(this.stateValue)
          ) {
            this.beginWakeCapture();
          }
          return;
        }
        this.handlers.onEngine?.({ capability, status, detail });
        // No engine served the attempted capability (or wake is not
        // configured) - honest terminal state, never a fake armed state.
        this.dispatch({
          type: "engine_missing",
          detail: `${capability} ${status || "unavailable"}${detail ? ` — ${detail}` : ""}`,
        });
        this.send({ type: "disarm" }); // drop any server-side session; its ack is absorbed
        if (this.modeValue === "conversation") this.send({ type: "conversation_stop" });
        this.armPhase = "idle";
        this.modeValue = "idle";
        this.conversationPaused = false;
        this.conversationTurnPending = false;
        this.conversationUtteranceId = null;
        this.teardownMic();
        return;
      }
      case "error": {
        const message =
          typeof msg["message"] === "string" ? msg["message"] : "unknown server error";
        if (this.stateValue === "processing" && this.modeValue !== "conversation")
          this.dispatch({ type: "transcript_failed" });
        this.handlers.onError?.(message);
        if (
          this.modeValue === "conversation" &&
          this.conversationPaused &&
          !this.conversationTurnPending
        ) {
          void this.resumeConversation();
        } else if (this.modeValue === "conversation" && !this.conversationPaused) {
          this.stopConversation();
        }
        return;
      }
      default:
        // Unknown event: server is authoritative; surface nothing speculative.
        return;
    }
  }
}

// Single active session registry so playback outside the session (autoplay
// `speak`) can honestly mark the SPEAKING state without prop-drilling the tree.
interface VoicePlaybackRegistration {
  started(): void;
  finished(): void;
}

let activePlayback: VoicePlaybackRegistration | null = null;

function notifyVoicePlayback(active: boolean): void {
  if (!activePlayback) return;
  if (active) activePlayback.started();
  else activePlayback.finished();
}
