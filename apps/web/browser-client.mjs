/** Small dependency-free client for Phoenix's start-once / replay-many run contract. */

export class ApiError extends Error {
  constructor(status, body) {
    const diagnostic = body?.diagnostic;
    const message = diagnostic?.message || body?.detail || body?.error || `HTTP ${status}`;
    super(typeof message === "string" ? message : JSON.stringify(message));
    this.name = "ApiError";
    this.status = status;
    this.diagnostic = diagnostic || null;
  }
}

export async function responseJson(response) {
  if (response.status === 204) return null;
  const text = await response.text();
  let body;
  try { body = text ? JSON.parse(text) : null; }
  catch { body = { detail: text || `HTTP ${response.status}` }; }
  if (!response.ok) throw new ApiError(response.status, body);
  return body;
}

/** SSE framing supports CRLF, multiline data, comments and arbitrary byte boundaries. */
export class SseParser {
  constructor(onFrame) {
    this.onFrame = onFrame;
    this.buffer = "";
    this.data = [];
    this.event = "message";
    this.id = "";
  }

  push(text, final = false) {
    this.buffer += text;
    if (this.buffer.length > 4 * 1024 * 1024) throw new Error("SSE frame exceeds the 4 MiB limit");
    for (;;) {
      const match = /[\r\n]/.exec(this.buffer);
      if (!match) break;
      const at = match.index;
      if (this.buffer[at] === "\r" && at === this.buffer.length - 1 && !final) break;
      const width = this.buffer.slice(at, at + 2) === "\r\n" ? 2 : 1;
      const line = this.buffer.slice(0, at);
      this.buffer = this.buffer.slice(at + width);
      this.line(line);
    }
    // An unframed EOF is not an acknowledged event. Replay it on the next connection.
  }

  line(line) {
    if (!line) {
      if (this.data.length) this.onFrame({ event: this.event, id: this.id, data: this.data.join("\n") });
      this.data = [];
      this.event = "message";
      return;
    }
    if (line.startsWith(":")) return;
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    let value = colon < 0 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "data") this.data.push(value);
    else if (field === "event") this.event = value;
    else if (field === "id" && !value.includes("\0")) this.id = value;
  }
}

function aborted(signal) {
  if (signal?.aborted) throw signal.reason || new DOMException("Aborted", "AbortError");
}

function delay(ms, signal) {
  return new Promise((resolve, reject) => {
    aborted(signal);
    const abort = () => { clearTimeout(timer); reject(signal.reason || new DOMException("Aborted", "AbortError")); };
    const timer = setTimeout(() => { signal?.removeEventListener("abort", abort); resolve(); }, ms);
    signal?.addEventListener("abort", abort, { once: true });
  });
}

/** Read-only reconnects. This function never starts, resumes or repeats a tool/model call. */
export async function observeRun({
  runId, cursor = 0, fetchImpl = fetch, signal, onEvent = () => {}, onState = () => {},
  onConnection = () => {}, retries = 8, wait = delay,
}) {
  let failures = 0;
  let state = null;
  for (;;) {
    aborted(signal);
    const before = cursor;
    try {
      onConnection(failures ? "reconnecting" : "connecting");
      const response = await fetchImpl(`/api/runs/${encodeURIComponent(runId)}/chat/events/stream?cursor=${cursor}`, {
        method: "GET", headers: { Accept: "text/event-stream", "Last-Event-ID": String(cursor) }, signal,
      });
      if (!response.ok) await responseJson(response);
      if (!response.body) throw new Error("This browser did not receive an event stream");
      onConnection("connected");
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let protocolError = null;
      const parser = new SseParser((frame) => {
        if (protocolError) return;
        try {
          const body = JSON.parse(frame.data);
          if (frame.event === "run-state") {
            if (body.id !== runId) throw new Error("The event stream returned a different run ID");
            state = body;
            onState(body);
          } else if (frame.event === "error") {
            throw new Error(body.message || "Run observation was interrupted");
          } else {
            const seq = Number(frame.id || body.seq);
            if (!Number.isSafeInteger(seq) || seq < 1 || body.run_id !== runId) throw new Error("Invalid run event identity");
            if (seq <= cursor) return;
            onEvent(body);
            // Advance only after the consumer accepted the event. Replayed IDs are ignored.
            cursor = seq;
          }
        } catch (error) { protocolError = error; }
      });
      try {
        while (!state) {
          aborted(signal);
          const { done, value } = await reader.read();
          if (done) { parser.push(decoder.decode(), true); break; }
          parser.push(decoder.decode(value, { stream: true }));
          if (protocolError) throw protocolError;
        }
        if (protocolError) throw protocolError;
      } finally {
        await reader.cancel().catch(() => {});
        reader.releaseLock();
      }
      if (state) { onConnection("finished"); return { cursor, state }; }
      throw new Error("Connection closed before the run's terminal state; reconnecting to the same run");
    } catch (error) {
      aborted(signal);
      if (error instanceof ApiError && [400, 401, 403, 404].includes(error.status)) throw error;
      failures = cursor > before ? 1 : failures + 1;
      if (failures > retries) { onConnection("disconnected"); throw error; }
      onConnection("reconnecting", error);
      await wait(Math.min(500 * 2 ** (failures - 1), 8000), signal);
    }
  }
}

/** A deterministic projection shared by live display, replay, and tests. */
export class RunProjection {
  constructor(runId) {
    this.runId = runId;
    this.cursor = 0;
    this.text = "";
    this.tools = new Map();
    this.progress = [];
    this.diff = null;
    this.diagnostic = null;
    this.state = "created";
    this.model = null;
    this.replyCompleted = false;
  }

  apply(row) {
    if (row.run_id !== this.runId || !Number.isSafeInteger(row.seq) || row.seq <= this.cursor) return false;
    this.cursor = row.seq;
    const event = row.payload || {};
    if (row.kind === "chat.accepted") this.model = event.model || this.model;
    if (row.kind === "chat.error") this.diagnostic = event;
    if (row.kind === "run.state_changed") this.state = event.to || this.state;
    if (row.kind === "turn.diff") this.diff = event.unified_diff ?? event.diff ?? "";
    if (row.kind === "chat.stream") {
      switch (event.type) {
        case "started": this.text = ""; this.state = "running"; this.diagnostic = null; this.replyCompleted = false; break;
        case "text_delta": this.text += event.text || ""; break;
        case "turn_diff": this.diff = event.unified_diff; break;
        case "tool_call_started": this.tools.set(event.call_id, { ...event, state: "running" }); break;
        case "tool_call_completed": this.tools.set(event.call_id, { ...this.tools.get(event.call_id), ...event, state: event.status || (event.is_error ? "failed" : "completed") }); break;
        case "error": if (event.diagnostic) this.diagnostic = event.diagnostic; break;
        case "completed": this.state = "completed"; this.replyCompleted = true; break;
      }
    }
    if (!(row.kind === "chat.stream" && ["text_delta", "context_fragments"].includes(event.type))) {
      this.progress.push(row);
      if (this.progress.length > 150) this.progress.shift();
    }
    return true;
  }
}
