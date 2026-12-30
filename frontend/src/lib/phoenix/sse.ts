/**
 * The streaming bridge: the Phoenix runtime's event stream, translated into
 * the frame vocabulary this UI's reducer reads.
 *
 * The two protocols disagree in shape, not in meaning:
 *
 *  - Phoenix emits unnamed frames whose payload carries a `type` discriminator
 *    (`text_delta`, `tool_call_started`, `tool_call_completed`, `completed`,
 *    `error`); the reducer reads named frames (`metadata`, `messages/partial`,
 *    `end`, `error`);
 *  - Phoenix's text frames are increments; the reducer's `messages/partial`
 *    frames are snapshots, so the text has to be accumulated before it is
 *    sent;
 *  - the reducer orders the parts of one message by the frame's `id`, and it
 *    refuses a message that arrives without one, so every frame the relay
 *    writes carries a numeric id.
 *
 * The translation is deliberately lossless in the directions that matter: the
 * answer text, the tool calls and their results, and the run's outcome all
 * survive the crossing. A frame the reducer has no use for is dropped rather
 * than smuggled across under a different name.
 */

/** The one streamed answer, plus the calls it made. */
interface StreamState {
  runId: string;
  messageId: string;
  text: string;
  calls: Array<{ id: string; name: string; args: unknown }>;
  nextEventId: number;
  started: boolean;
  /** True once the run reached its terminal frame. */
  ended: boolean;
  /** At most one disclosure per stream; repeated bad frames do not spam it. */
  gapEmitted: boolean;
}

/** One frame the reducer reads. */
interface GatewayFrame {
  event: string;
  data: unknown;
}

/** The reducer's snapshot of the answer, as one frame. */
function answerFrame(state: StreamState): GatewayFrame {
  return {
    event: "messages/partial",
    data: {
      id: state.messageId,
      type: "ai",
      content: state.text,
      additional_kwargs: {},
      ...(state.calls.length ? { tool_calls: state.calls } : {}),
    },
  };
}

/** The reducer's tool-result shape: the result of a call, filed against it. */
function toolResultFrame(callId: string, output: string, status: string): GatewayFrame {
  return {
    event: "messages/partial",
    data: [
      {
        type: "tool",
        tool_call_id: callId,
        content: output,
        status,
      },
    ],
  };
}

/** The runtime's verdict names, shared by live frames and restored history. */
export function toolStatus(status: unknown, failed: boolean): string {
  if (failed) return "error";
  const name = typeof status === "string" ? status.trim().toLowerCase() : "";
  if (name === "completed" || name === "success" || name === "ok") return "success";
  if (name === "failed" || name === "error") return "error";
  if (name === "declined" || name === "denied" || name === "aborted" || name === "cancelled")
    return "error";
  if (name === "partial" || name === "partial_success") return "partial_success";
  return "unknown";
}

/** Serialize one frame the way the SSE grammar requires. */
function encodeFrame(frame: GatewayFrame, eventId: number): string {
  const payload = JSON.stringify(frame.data ?? {});
  return `id: ${eventId}\nevent: ${frame.event}\ndata: ${payload}\n\n`;
}

/**
 * Translate the runtime's event stream into the reducer's frames.
 *
 * The returned stream is a byte stream of the reducer's own frames, with the
 * `text/event-stream` content type. The runtime's frames are read one at a
 * time and turned into zero or more reducer frames: a text delta becomes one
 * snapshot, a completed call becomes one tool result, and the run's end
 * becomes the closing frame the reducer waits for.
 */
export function translateRunStream(
  upstream: ReadableStream<Uint8Array>,
  threadId: string,
): ReadableStream<Uint8Array> {
  const maxFrameBytes = 1024 * 1024;
  const decodeChunkBytes = 64 * 1024;
  const encoder = new TextEncoder();
  const state: StreamState = {
    runId: "",
    messageId: "",
    text: "",
    calls: [],
    nextEventId: 0,
    started: false,
    ended: false,
    gapEmitted: false,
  };
  // A frame can be split across two byte chunks, and a multi-byte character
  // can straddle the boundary, so the text is decoded as a stream and the
  // unterminated tail is carried into the next chunk.
  const decoder = new TextDecoder("utf-8");
  let pending = "";
  const emitFrames = (
    frames: GatewayFrame[],
    controller: TransformStreamDefaultController<Uint8Array>,
  ) => {
    for (const frame of frames) {
      state.nextEventId += 1;
      controller.enqueue(encoder.encode(encodeFrame(frame, state.nextEventId)));
    }
  };
  const terminateForOversizedFrame = (controller: TransformStreamDefaultController<Uint8Array>) => {
    emitFrames(
      translateOne(
        {
          data: null,
          malformed: true,
          reason: "Runtime SSE frame exceeded the 1 MiB limit.",
        },
        state,
        threadId,
      ),
      controller,
    );
    if (!state.ended) {
      state.ended = true;
      emitFrames([{ event: "end", data: {} }], controller);
    }
    controller.terminate();
  };
  const drain = (controller: TransformStreamDefaultController<Uint8Array>): boolean => {
    const complete = pending.split(/\r?\n\r?\n/);
    pending = complete.pop() ?? "";
    for (const block of complete) {
      if (encoder.encode(block).byteLength > maxFrameBytes) {
        terminateForOversizedFrame(controller);
        return false;
      }
      for (const frame of decodeUpstreamFrames(block)) {
        emitFrames(translateOne(frame, state, threadId), controller);
      }
    }
    if (encoder.encode(pending).byteLength > maxFrameBytes) {
      terminateForOversizedFrame(controller);
      return false;
    }
    return true;
  };

  return upstream.pipeThrough(
    new TransformStream<Uint8Array, Uint8Array>({
      transform(chunk, controller) {
        for (let offset = 0; offset < chunk.byteLength; offset += decodeChunkBytes) {
          const end = Math.min(offset + decodeChunkBytes, chunk.byteLength);
          pending += decoder.decode(chunk.subarray(offset, end), { stream: true });
          if (!drain(controller)) return;
        }
      },
      flush(controller) {
        // The runtime closed the stream without a terminal frame. The reducer
        // treats a stream that never ends as a dropped connection and tries
        // to rejoin, so the run is closed here instead: the truth is that the
        // answer stopped, not that it might still arrive.
        //
        // A run that already reported its own end is not closed twice.
        if (state.started && !state.ended) {
          state.ended = true;
          state.nextEventId += 1;
          controller.enqueue(
            encoder.encode(encodeFrame({ event: "end", data: {} }, state.nextEventId)),
          );
        }
      },
    }),
  );
}

/** One runtime frame, already split out of the byte stream. */
interface UpstreamFrame {
  data: unknown;
  /** A frame the runtime wrote but this relay could not read. */
  malformed?: boolean;
  reason?: string;
}

/**
 * Split one complete block of the runtime's stream into frames.
 *
 * The runtime writes `data:` lines separated by a blank line. A comment line
 * is the keep-alive and carries nothing; a frame that is not JSON is marked
 * malformed so the relay can disclose the gap instead of silently losing it.
 */
function decodeUpstreamFrames(block: string): UpstreamFrame[] {
  const trimmed = block.trim();
  if (!trimmed) return [];
  const dataLines: string[] = [];
  for (const line of trimmed.split("\n")) {
    if (line.startsWith(":")) continue;
    if (line.startsWith("data:")) dataLines.push(line.slice(5).trimStart());
  }
  if (!dataLines.length) return [];
  const raw = dataLines.join("\n");
  try {
    return [{ data: JSON.parse(raw) }];
  } catch {
    // Do not pretend the transcript is complete. The reducer's `gap` frame is
    // the honest vocabulary for "a frame arrived that we could not read".
    return [{ data: null, malformed: true, reason: "Malformed runtime frame (not JSON)." }];
  }
}

/** The reducer's frames for one runtime frame. */
function translateOne(frame: UpstreamFrame, state: StreamState, threadId: string): GatewayFrame[] {
  if (state.ended) return [];
  const payload = frame.data;
  const unreadable = frame.malformed
    ? (frame.reason ?? "Malformed runtime frame.")
    : payload === null || typeof payload !== "object" || Array.isArray(payload)
      ? "Runtime frame was not a JSON object."
      : null;
  if (unreadable) {
    // A terminal run has already reported its outcome; a trailing bad frame
    // cannot reopen it, but it is still logged by the disclosure frame when
    // the run was in flight.
    if (state.gapEmitted) return [];
    state.gapEmitted = true;
    return [
      {
        event: "gap",
        data: {
          ...(state.runId ? { run_id: state.runId } : {}),
          reason: unreadable,
          thread_id: threadId,
        },
      },
    ];
  }
  const event = payload as Record<string, unknown>;
  const type = typeof event["type"] === "string" ? event["type"] : "";
  const runId = typeof event["run_id"] === "string" ? event["run_id"] : "";

  if (type === "started" && runId && !state.started) {
    state.started = true;
    state.runId = runId;
    // The streamed answer is filed under the run's identity, and the history
    // carries the same run identity, so the two are recognised as one
    // message when the transcript is reconciled with the stored history.
    state.messageId = `phx-stream-${runId}`;
    return [{ event: "metadata", data: { run_id: runId, thread_id: threadId } }];
  }

  if (!state.started) {
    // A frame before the run announced itself carries no run identity, and
    // the reducer files such frames as pending. Waiting for the announcement
    // keeps the transcript from growing an orphan message.
    return [];
  }

  if (type === "text_delta") {
    const delta = typeof event["text"] === "string" ? event["text"] : "";
    if (!delta) return [];
    state.text += delta;
    return [answerFrame(state)];
  }

  if (type === "tool_call_started") {
    const callId = typeof event["call_id"] === "string" ? event["call_id"] : "";
    const name = typeof event["tool"] === "string" ? event["tool"] : "";
    if (!callId) return [];
    if (!state.calls.some((call) => call.id === callId)) {
      state.calls.push({ id: callId, name, args: event["arguments"] ?? {} });
    }
    return [answerFrame(state)];
  }

  if (type === "tool_call_completed") {
    const callId = typeof event["call_id"] === "string" ? event["call_id"] : "";
    if (!callId) return [];
    const output =
      typeof event["output"] === "string"
        ? event["output"]
        : JSON.stringify(event["structured"] ?? "");
    const status = toolStatus(event["status"], event["is_error"] === true);
    return [toolResultFrame(callId, output, status)];
  }

  if (type === "completed") {
    state.ended = true;
    return [
      { event: "end", data: { run_id: state.runId, message_id: event["message_id"] ?? null } },
    ];
  }

  if (type === "error") {
    const message = typeof event["message"] === "string" ? event["message"] : "The run failed.";
    const cancelled = event["cancelled"] === true;
    // The run is over: a failure is a terminal frame, so the stream is not
    // closed a second time when the runtime hangs up.
    state.ended = true;
    return [
      {
        event: "error",
        data: { message: cancelled ? "The run was cancelled." : message, run_id: state.runId },
      },
    ];
  }

  // `turn_diff`, `context_fragments` and anything the runtime adds later have
  // no place in the reducer's vocabulary, so they are not smuggled across.
  return [];
}
