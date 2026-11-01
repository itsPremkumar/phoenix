/** Deterministic protocol fixtures, not a real provider or evidence of tool execution. */
export const FILE_PROOF = "PHOENIX_FILE_PROOF\n";
export const TOOL_VERIFIED = "PHOENIX_TOOL_VERIFIED";
export const TOOL_REFUSED = "PHOENIX_TOOL_REFUSED";
export const WAITING_MARKER = "PHOENIX_WAITING_FOR_CANCELLATION";

/** Bounded routing evidence only: never retain prompts, tool output or credentials. */
export function modelRequestObservation(body, sequence) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  return {
    sequence,
    model: typeof body?.model === "string" ? body.model.slice(0, 128) : null,
    tool_result_ids: messages.filter((message) => message?.role === "tool"
      && typeof message.tool_call_id === "string").slice(-4).map((message) => message.tool_call_id.slice(0, 256)),
  };
}

function text(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map((part) => typeof part?.text === "string" ? part.text : "").join("\n");
  return "";
}

export function scriptedReply(body) {
  if (!body || !Array.isArray(body.messages)) throw new Error("Fixture request requires messages");
  let user = -1;
  for (let index = body.messages.length - 1; index >= 0; index--) {
    if (body.messages[index]?.role === "user") { user = index; break; }
  }
  const prompt = user < 0 ? "" : text(body.messages[user].content);
  if (prompt.includes("[fixture:cancel]") || prompt.includes("[fixture:crash]")) {
    return { content: WAITING_MARKER, hold: true };
  }
  if (!prompt.includes("[fixture:tool]") && !prompt.includes("[fixture:deny]")) {
    return { content: "PHOENIX_ISOLATED_OK" };
  }
  const results = body.messages.slice(user + 1).filter((message) => message?.role === "tool");
  const path = prompt.includes("[fixture:deny]") ? "e2e-denied.txt"
    : prompt.includes("[fixture:secondary]") ? "e2e-secondary.txt" : "e2e-proof.txt";
  if (results.length === 0) {
    return { calls: [{ id: "fixture-write", type: "function", function: {
      name: "fs_write", arguments: JSON.stringify({ path, content: FILE_PROOF }),
    } }] };
  }
  const last = results.at(-1);
  if (last.tool_call_id === "fixture-write") {
    if (/denied|refused|rejected|not approved|not authorized|permission denied/i.test(text(last.content))) {
      return { content: TOOL_REFUSED };
    }
    return { calls: [{ id: "fixture-read", type: "function", function: {
      name: "fs_read", arguments: JSON.stringify({ path }),
    } }] };
  }
  return { content: last.tool_call_id === "fixture-read" && text(last.content).includes(FILE_PROOF.trim())
    ? TOOL_VERIFIED : "PHOENIX_TOOL_NOT_VERIFIED" };
}

/** Emit both OpenAI-compatible blocking and streaming responses through the same fixture. */
export function writeScriptedResponse(body, response, id, reply, onHold = () => () => {}) {
  const model = typeof body.model === "string" ? body.model : "fixture-model";
  const usage = { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 };
  const finish = reply.calls ? "tool_calls" : "stop";
  if (!body.stream) {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ id, object: "chat.completion", model, choices: [{ index: 0,
      message: { role: "assistant", content: reply.content ?? null, ...(reply.calls ? { tool_calls: reply.calls } : {}) },
      finish_reason: finish }], usage }));
    return;
  }
  response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
  const chunk = (delta, finishReason = null, accounting) => response.write(`data: ${JSON.stringify({ id,
    object: "chat.completion.chunk", model, choices: [{ index: 0, delta, finish_reason: finishReason }],
    ...(accounting ? { usage: accounting } : {}) })}\n\n`);
  chunk({ role: "assistant", ...(reply.content ? { content: reply.content } : {}),
    ...(reply.calls ? { tool_calls: reply.calls.map((call, index) => ({ ...call, index })) } : {}) });
  if (reply.hold) {
    const release = onHold();
    // Bounded fixture lifetime. The cancellation/restart cases must close this
    // socket before the deadline; a timed-out fixture is not a successful stop.
    const deadline = setTimeout(() => response.end(), 45000);
    response.once("close", () => { clearTimeout(deadline); release(); });
    return;
  }
  chunk({}, finish, usage);
  response.end("data: [DONE]\n\n");
}
